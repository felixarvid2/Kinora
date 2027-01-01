import { afterEach, expect, it, vi } from "vitest";
import type { PlaybackSnapshot, PlayerCommand, RemoteServer, Track } from "@/types/api";
import * as player from "@/stores/player";
import { backend } from "./backend";
import { chooseSync } from "./catalogueSync";
import { identity, poll, receiveScreen, sendScreen, type Media, type Request, type Transfer } from "./screenTransfer";
import { openScreen } from "./screenSource";

const server: RemoteServer = { id: 2, name: "Home", username: "Ada", url: "https://kinora.test", streamMaxHeight: null, createdAt: 1 };
const location = "kinora-stream://v1/org.kinora.open-streams/series/tt1234567/2/3";
const signal = new AbortController().signal;
afterEach(() => {
  delete window.__KINORA_LOCKED__;
  delete window.__KINORA_TV__;
  chooseSync(server, false);
  vi.useRealTimers();
  vi.restoreAllMocks();
});

function snapshot(target: boolean, paused: boolean) {
  return {
    location, hasVideo: true, paused, idle: false, position: 1740.25, duration: 3540,
    audioTrack: target ? 4 : 1, subtitleTrack: target ? null : 2, secondarySubtitleTrack: target ? null : 3,
    mediaTitle: "https://private.invalid/key", audioDelay: target ? 0 : -0.3, subtitleDelay: target ? 0 : 0.75,
    tracks: [
      { kind: "audio", id: 4, language: "sv" },
      { kind: "audio", id: target ? 9 : 1, language: target ? "en" : "eng", title: "Main" },
      { kind: "subtitle", id: target ? 6 : 2, language: target ? "sv" : "swe", hearingImpaired: true },
      { kind: "subtitle", id: target ? 8 : 3, language: "eng" },
    ] as Track[],
  } as PlaybackSnapshot;
}

function pair(paused = false, fault?: string) {
  chooseSync(server, true);
  const a = snapshot(false, paused);
  const b = snapshot(true, true);
  if (fault === "language") b.tracks = b.tracks.filter(t => !t.hearingImpaired);
  const calls: string[] = [];
  let transfer: Transfer;
  let receiver: Promise<unknown> | undefined;
  let overlap = false;
  const exchange = async (_: typeof server, r: Request) => {
    calls.push(r.action);
    switch (r.action) {
      case "poll": throw new Error();
      case "offer":
        transfer = { id: "request", device: "android", phase: "offered", media: r.media };
        if (fault === "decline") transfer.phase = "cancelled";
        else receiver = receiveScreen(server, { ...transfer }, signal, async key => {
          expect(key).toBe(location);
          if (!paused) a.position += 3.125;
        }, port(b)).catch(e => e.message);
        break;
      case "ready": transfer.phase = "ready"; break;
      case "commit":
        transfer.media = { ...transfer.media, positionMs: r.positionMs, paused: r.paused };
        transfer.phase = "committed";
        break;
      case "take":
        if (fault === "disconnect") throw new Error("offline");
        transfer.phase = "taken";
        break;
      case "finish": transfer.phase = "finished"; break;
      case "cancel":
        if (transfer.phase === "taken" || transfer.phase === "finished") throw new Error();
        transfer.phase = "cancelled";
        break;
      case "status":
        if (fault === "lostAck" && transfer.phase === "finished") throw new Error("offline");
    }
    return { ...transfer };
  };
  const port = (s: PlaybackSnapshot) => ({
    screenExchange: exchange,
    playerState: async () => ({ ...s }),
    screenStage: async (_: string, action: string) => {
      calls.push(action);
      if (action === "frame") return 1;
      if (action === "complete") s.idle = true;
      return fault === "edition" && s === b ? 2 : 1;
    },
    player: async (c: PlayerCommand) => {
      calls.push(c.type);
      switch (c.type) {
        case "play": s.paused = false; break;
        case "pause": s.paused = true; break;
        case "seek_to": s.position = c.seconds; break;
        case "set_audio_track": s.audioTrack = c.id; break;
        case "set_subtitle_track": s.subtitleTrack = c.id; break;
        case "set_secondary_subtitle_track": s.secondarySubtitleTrack = c.id; break;
        case "set_audio_delay": s.audioDelay = c.seconds; break;
        case "set_subtitle_delay": s.subtitleDelay = c.seconds; break;
      }
      overlap ||= !a.paused && !b.paused;
    },
  });
  const result = sendScreen(server, location, "ticket", signal, port(a)).catch(e => e.message);
  return { a, b, result, calls, receiver: () => receiver, overlap: () => overlap, media: () => transfer.media };
}

it("transfers the final paused position, matches local tracks, delays and pause intent in 40 exchanges", async () => {
  vi.useFakeTimers();
  for (let n = 0; n < 40; n++) {
    const paused = n % 3 === 0;
    const run = pair(paused);
    await vi.runAllTimersAsync();
    expect(await run.result).toBeUndefined();
    expect(await run.receiver()).toBeUndefined();
    expect(run.overlap()).toBe(false);
    expect(run.a.idle).toBe(true);
    expect(run.b).toMatchObject({ paused, position: run.a.position, audioTrack: 9, subtitleTrack: 6,
      secondarySubtitleTrack: 8, audioDelay: -0.3, subtitleDelay: 0.75 });
    expect(run.calls.indexOf("ready")).toBeLessThan(run.calls.indexOf("hold"));
    expect(run.calls.indexOf("take")).toBeLessThan(run.calls.indexOf("accept"));
    expect(run.media()).toMatchObject({ catalogue: location, edition: 1, positionMs: run.a.position * 1000 });
    expect(JSON.stringify(run.media())).not.toMatch(/private|https|Main|Track/);
  }
});

it.each(["decline", "edition", "language", "disconnect", "lostAck"])("handles %s without duplicate playback", async fault => {
  vi.useFakeTimers();
  const run = pair(false, fault);
  await vi.runAllTimersAsync();
  expect(await run.result).toBe(fault === "lostAck" ? "uncertain" : "cancelled");
  expect(run.overlap()).toBe(false);
  expect(run.a.paused).toBe(fault === "lostAck");
  expect(run.b.paused).toBe(fault !== "lostAck");
  if (fault === "disconnect") expect(run.calls).toContain("release");
  if (fault === "edition" || fault === "language") expect(run.calls).toContain("discard");
  if (fault === "decline" || fault === "edition") expect(run.calls).not.toContain("pause");
});

it("advertises TV only when unlocked and keeps old servers on manual transfer", async () => {
  const request = vi.spyOn(backend, "screenExchange").mockResolvedValue(null);
  window.__KINORA_LOCKED__ = true;
  await expect(poll(server, true)).rejects.toThrow();
  expect(request).not.toHaveBeenCalled();
  window.__KINORA_LOCKED__ = false;
  window.__KINORA_TV__ = true;
  expect(await poll(server, true)).toBeNull();
  expect(request).toHaveBeenCalledWith(server, { action: "poll", device: "androidTv", available: true, catalogue: false });
});

it("opens only the matched server item or the receiving profile's own copy, paused", async () => {
  const remote = vi.spyOn(backend, "playRemote").mockResolvedValue({ location, start: 0 });
  const download = vi.spyOn(backend, "playDownload").mockResolvedValue({ location, start: 0 });
  vi.spyOn(backend, "downloads").mockResolvedValue([{ id: 84, streamLocation: location, status: "done" }] as Awaited<ReturnType<typeof backend.downloads>>);
  expect(identity(server, "https://other.invalid/api/items/12/stream")).toBeUndefined();
  await openScreen(server, "Movie", server.url + "/api/items/12/stream", { item: 12 } as Media, signal);
  expect(remote).toHaveBeenCalledWith(server.id, [12], 0, ["Movie"], true);
  await expect(openScreen(server, "Episode", location, { catalogue: location } as Media, signal)).rejects.toThrow();
  chooseSync(server, true);
  await openScreen(server, "Episode", location, { catalogue: location } as Media, signal);
  expect(download).toHaveBeenCalledExactlyOnceWith(84, true);
});

it("resolves the receiver's cached episode without opening an uncached peer or another episode", async () => {
  chooseSync(server, true);
  vi.spyOn(backend, "downloads").mockResolvedValue([]);
  vi.spyOn(backend, "catalogueVersions").mockResolvedValue([]);
  vi.spyOn(backend, "streamReplay").mockResolvedValue(null);
  vi.spyOn(backend, "savedStreams").mockResolvedValue([]);
  vi.spyOn(backend, "stremioList").mockResolvedValue([
    { id: "local", types: ["series"], name: "Local", torrentio: false, host: "example.test" },
  ]);
  const file = { key: "chosen", name: "RD+", title: "Series", filename: "Series.S02E03.mkv",
    size: null, hash: null, fileIdx: null, cached: true };
  const lookup = vi.spyOn(backend, "stremioStreams").mockResolvedValue([
    { ...file, key: "wrong", filename: "Series.S02E04.mkv" },
    { ...file, key: "peer", cached: false, hash: "a".repeat(40) }, file,
  ]);
  const play = vi.spyOn(player, "playCatalogueStream").mockResolvedValue({ location, start: 5, filename: file.filename });
  await openScreen(server, "Series", location, { catalogue: location } as Media, signal);
  expect(lookup).toHaveBeenCalledWith("local", "tt1234567:2:3", false, signal);
  expect(play).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({
    location, source: "stremio:local/chosen", torrent: false,
  }), signal, undefined, true);
});
