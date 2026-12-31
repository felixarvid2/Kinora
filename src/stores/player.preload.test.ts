import { afterEach, expect, it, vi } from "vitest";
import { backend, PLAYER_ERROR_EVENT, PLAYER_ENDED_EVENT, PLAYER_STATE_EVENT, QUEUE_EVENT } from "@/services/backend";
import { emit } from "@/services/mock";
import * as episodes from "@/services/streamEpisodes";
import type { Selection } from "@/services/savedStreams";
import type { PlaybackSnapshot } from "@/types/api";
import { replacements, playCatalogueStream, playDownloaded, rememberReceiver, usePlayer } from "./player";
import { rememberTrack } from "@/services/seriesTracks";

import * as device from "@/lib/device";
import { setMobileBudget } from "@/services/preloadPolicy";
import { useSettings } from "./settings";

const first = "kinora-stream://v1/demo/series/show/1/1";
const second = "kinora-stream://v1/demo/series/show/1/2";
const choice: Selection = {
  title: "Next", location: second, filename: "Show.S01E02.mkv",
  kind: "torrent", torrent: true, source: "magnet:?xt=urn:btih:" + "a".repeat(40),
  images: [], quality: "1080p", year: null,
};
const result = { title: choice.title, location: second, choices: [choice] };

let off: (() => void) | undefined;
afterEach(() => {
  off?.();
  localStorage.clear();
  usePlayer.setState({ episode: null, upcoming: null });
  vi.restoreAllMocks();
});

async function setup(context: Partial<episodes.EpisodeContext> = {}) {
  // Only tick() drives the simulated first episode. Otherwise the preview
  // player's 250 ms timer can overwrite a selected track and seek back to
  // the start between our final state change and EOF on a busy runner.
  await backend.playStream(first, "https://example.test/first.mp4", "First", undefined, undefined, true);
  await useSettings.getState().load();
  off = await usePlayer.getState().connect();
  const state = { ...usePlayer.getState().snapshot!, paused: false };
  usePlayer.setState({ snapshot: state, episode: { ...choice, location: first, ...context } });
  const lookup = vi.spyOn(episodes, "resolveNextEpisode").mockResolvedValue(result);
  const warm = vi.spyOn(backend, "preloadStreamTorrent");
  const open = vi.spyOn(backend, "streamPluginTorrent");
  const tick = (patch: Partial<PlaybackSnapshot> = {}) =>
    emit(PLAYER_STATE_EVENT, { ...state, duration: 1800, position: 1740, cacheSeconds: 30, ...patch });
  const end = (reason = "eof") => emit(PLAYER_ENDED_EVENT, { location: first, reason });
  return { lookup, warm, open, tick, end };
}

it("prepares a single matching torrent, leaves the current queue alone and reuses the lookup at EOF", async () => {
  const { lookup, warm, open, tick, end } = await setup();
  tick({ position: 1709 });
  tick({ buffering: true });
  tick({ cacheSeconds: 3 });
  tick({ paused: true });
  expect(lookup).not.toHaveBeenCalled();
  tick();
  tick();
  await vi.waitFor(() => expect(warm).toHaveBeenCalledTimes(1));
  expect(warm).toHaveBeenCalledWith({ source: choice.source, filename: choice.filename, season: 1, episode: 2 }, expect.any(AbortSignal));
  expect(open).not.toHaveBeenCalled();
  expect(usePlayer.getState().queue?.entries[0]?.location).toBe(first);
  expect(usePlayer.getState().upcoming).toBeNull();
  tick({ position: 1800 });
  end();
  await vi.waitFor(() => expect(usePlayer.getState().episode?.location).toBe(second));
  expect(lookup).toHaveBeenCalledTimes(1);
  expect(open).toHaveBeenCalledTimes(1);
});

it.each(["seek", "pause", "buffer", "stop", "queue", "disable"])("cancels the background read on %s", async (action) => {
  const { warm, tick, open, end } = await setup();
  tick();
  await vi.waitFor(() => expect(warm).toHaveBeenCalledOnce());
  const signal = warm.mock.calls[0]![1];
  if (action === "seek") tick({ position: 30 });
  if (action === "pause") tick({ paused: true });
  if (action === "buffer") tick({ buffering: true });
  if (action === "stop") end("stopped");
  if (action === "queue") emit(QUEUE_EVENT, { ...usePlayer.getState().queue, hasNext: true });
  if (action === "disable") await useSettings.getState().update((s) => { s.playback.preload_stream_episodes = false; });
  expect(signal.aborted).toBe(true);
  expect(open).not.toHaveBeenCalled();
});

it.each([{ viaDebrid: true }, { torrent: false }])("does not start local P2P for %o", async (context) => {
  const { warm, tick, lookup } = await setup(context);
  tick();
  await lookup.mock.results[0]!.value;
  await Promise.resolve();
  expect(warm).not.toHaveBeenCalled();
});

it.each(["rd_expired", "rd_access", "rd_pending", "rd_limit", "rd_network"])(
  "offers RD+ replacements only for a source failure during autoplay (%s)", async (code) => {
    const { tick, lookup, end, warm, open } = await setup({ viaDebrid: true });
    const cloud = { ...choice, viaDebrid: true, source: choice.source + "&tr=private" };
    lookup.mockResolvedValue({ ...result, choices: [cloud] });
    const prepare = vi.spyOn(backend, "debridPlayTorrent").mockRejectedValue(new Error(code));
    tick();
    end();
    await vi.waitFor(() => expect(usePlayer.getState().upcoming?.failed).toBe(true));
    expect(prepare).toHaveBeenCalledOnce();
    expect(warm).not.toHaveBeenCalled();
    expect(open).not.toHaveBeenCalled();
    expect(usePlayer.getState().cloudFailure).toEqual(code === "rd_expired"
      ? { location: second, key: "a".repeat(40) } : undefined);
  },
);

it.each(["rd_expired", "rd_access", "rd_limit", "rd_network"])(
  "keeps one-tap autoplay read-only and retries only unavailable files (%s)", async (code) => {
    const { tick, lookup, end, warm, open } = await setup({ viaDebrid: true, automatic: true });
    const cloud = { ...choice, viaDebrid: true, automatic: true };
    lookup.mockResolvedValue({ ...result, choices: [cloud, { ...cloud, source: cloud.source.replace(/a{40}/, "b".repeat(40)) }] });
    const existing = vi.spyOn(backend, "debridPlayExisting").mockRejectedValue(new Error(code));
    const add = vi.spyOn(backend, "debridPlayTorrent");
    tick();
    end();
    await vi.waitFor(() => expect(usePlayer.getState().upcoming?.failed).toBe(true));
    expect(existing).toHaveBeenCalledTimes(code === "rd_expired" ? 2 : 1);
    expect(add).not.toHaveBeenCalled();
    expect(warm).not.toHaveBeenCalled();
    expect(open).not.toHaveBeenCalled();
  },
);

it("retries a failed speculative lookup only when the current episode finishes", async () => {
  const { tick, end, lookup, open } = await setup();
  lookup.mockRejectedValueOnce(new Error("offline"));
  tick();
  await Promise.resolve();
  tick();
  expect(lookup).toHaveBeenCalledOnce();
  end();
  await vi.waitFor(() => expect(open).toHaveBeenCalledOnce());
  expect(lookup).toHaveBeenCalledTimes(2);
});

it("keeps normal autoplay when preloading is disabled", async () => {
  const { tick, end, lookup, open } = await setup();
  await useSettings.getState().update((s) => { s.playback.preload_stream_episodes = false; });
  tick();
  expect(lookup).not.toHaveBeenCalled();
  end();
  await vi.waitFor(() => expect(open).toHaveBeenCalledOnce());
});

it("hands an in-flight lookup to autoplay when playback ends early", async () => {
  const { tick, end, lookup, open, warm } = await setup();
  let resolve!: (value: typeof result) => void;
  lookup.mockReturnValueOnce(new Promise((done) => { resolve = done; }));
  tick();
  end();
  resolve(result);
  await vi.waitFor(() => expect(open).toHaveBeenCalledOnce());
  expect(lookup).toHaveBeenCalledOnce();
  expect(warm).not.toHaveBeenCalled();
});

it("warms the next Cast torrent only with enough reserve and hands it to the TV", async () => {
  const { lookup, warm, tick } = await setup();
  const cast = { address: "192.168.10.5", name: "TV", quality: "auto" };
  const local = vi.spyOn(backend, "playStream");
  const start = vi.spyOn(backend, "castStart").mockResolvedValue(undefined);
  tick({ cacheSeconds: null });
  tick({ castDevice: "TV", cacheSeconds: 0 });
  tick({ castDevice: "TV", cacheSeconds: 12 });
  expect(lookup).not.toHaveBeenCalled();
  tick({ castDevice: "TV", cacheSeconds: 30 });
  await vi.waitFor(() => expect(warm).toHaveBeenCalledOnce());
  emit(PLAYER_ENDED_EVENT, { location: first, reason: "eof", cast });
  await vi.waitFor(() => expect(usePlayer.getState().episode?.location).toBe(second));
  emit(PLAYER_STATE_EVENT, { ...usePlayer.getState().snapshot, location: second, hasVideo: true, paused: false, idle: false, buffering: false });
  await vi.waitFor(() => expect(start).toHaveBeenCalledWith({ name: "TV", address: cast.address }, second, "auto", true));
  expect(local.mock.calls.at(-1)?.[5]).toBe(true);
  expect(lookup).toHaveBeenCalledOnce();
});

it("does metadata only on a direct cast without reserve data, and stops on a thin buffer", async () => {
  const { lookup, warm, tick } = await setup();
  tick({ castDevice: "TV", cacheSeconds: null });
  await vi.waitFor(() => expect(lookup).toHaveBeenCalledOnce());
  expect(warm).not.toHaveBeenCalled();
  const signal = lookup.mock.calls[0]![1]!;
  tick({ castDevice: "TV", cacheSeconds: 4 });
  expect(signal.aborted).toBe(true);
});

it("remembers default audio through EOF and cancels an outdated preload when it changes", async () => {
  const { lookup, warm, tick, end } = await setup();
  const tracks = usePlayer.getState().snapshot!.tracks.map((t) =>
    t.kind === "audio" && t.id === 2 ? { ...t, language: "swe", title: "Swedish" } : t);
  tick({ tracks });
  await vi.waitFor(() => expect(warm).toHaveBeenCalledOnce());
  expect(lookup.mock.calls[0]![0].audioLanguage).toBe("en");
  tick({ tracks, audioTrack: 2 });
  await vi.waitFor(() => expect(warm).toHaveBeenCalledTimes(2));
  expect(warm.mock.calls[0]![1].aborted).toBe(true);
  expect(lookup.mock.calls[1]![0].audioLanguage).toBe("sv");
  tick({ tracks: [], audioTrack: null, position: 1800 });
  end();
  await vi.waitFor(() => expect(usePlayer.getState().episode?.location).toBe(second));
  expect(lookup).toHaveBeenCalledTimes(2);
  expect(usePlayer.getState().snapshot?.paused).toBe(true);
});

it.each([false, true])("waits for the new runtime decision before autoplay (Cast %s)", async (casting) => {
  const { tick } = await setup();
  const player = vi.spyOn(backend, "player");
  const castStart = vi.spyOn(backend, "castStart").mockResolvedValue(undefined);
  const read = backend.playerState.bind(backend);
  const review = { id: 3, saved: 720, suggested: 600, previousDuration: 1800, duration: 1500 };
  vi.spyOn(backend, "playerState").mockImplementation(async () => {
    const s = await read();
    return s?.location === second ? { ...s, paused: true, resumeReview: review } : s;
  });
  const cast = casting ? { address: "192.168.10.5", name: "TV", quality: "auto" } : undefined;
  tick({ castDevice: cast?.name });
  emit(PLAYER_ENDED_EVENT, { location: first, reason: "eof", cast });
  await vi.waitFor(() => expect(usePlayer.getState().snapshot?.resumeReview).toEqual(review));
  expect(castStart).not.toHaveBeenCalled();
  expect(player).not.toHaveBeenCalledWith({ type: "play" });
  const accepted = { ...usePlayer.getState().snapshot, resumeReview: undefined, position: 610 };
  emit(PLAYER_STATE_EVENT, { ...accepted, buffering: true });
  await Promise.resolve();
  expect(castStart).not.toHaveBeenCalled();
  expect(player).not.toHaveBeenCalledWith({ type: "play" });
  emit(PLAYER_STATE_EVENT, { ...accepted, buffering: false });
  if (casting) {
    await vi.waitFor(() => expect(castStart).toHaveBeenCalledOnce());
    expect(player).not.toHaveBeenCalledWith({ type: "play" });
  } else {
    await vi.waitFor(() => expect(player).toHaveBeenCalledWith({ type: "play" }));
  }
});

it.each([false, true])("sets the right track before local playback or Cast (Cast %s)", async (casting) => {
  const { tick } = await setup();
  const player = vi.spyOn(backend, "player");
  const castStart = vi.spyOn(backend, "castStart").mockResolvedValue(undefined);
  const read = backend.playerState.bind(backend);
  vi.spyOn(backend, "playerState").mockImplementation(async () => {
    const s = await read();
    if (s?.location === second) {
      s.tracks = s.tracks.map((t) => t.kind === "audio"
        ? { ...t, language: t.id === 1 ? "ita" : "en-GB", title: null } : t);
    }
    return s;
  });
  const cast = casting ? { address: "192.168.10.5", name: "TV", quality: "auto" } : undefined;
  tick({ castDevice: cast?.name });
  emit(PLAYER_ENDED_EVENT, { location: first, reason: "eof", cast });
  await vi.waitFor(() => expect(player).toHaveBeenCalledWith({ type: "set_audio_track", id: 2 }));
  if (casting) {
    await vi.waitFor(() => expect(castStart).toHaveBeenCalledOnce());
    expect(player.mock.invocationCallOrder[0]).toBeLessThan(castStart.mock.invocationCallOrder[0]!);
    expect(player).not.toHaveBeenCalledWith({ type: "play" });
  } else {
    await vi.waitFor(() => expect(player).toHaveBeenLastCalledWith({ type: "play" }));
    expect(player).toHaveBeenNthCalledWith(1, { type: "set_audio_track", id: 2 });
  }
});

it("tries the next candidate when real tracks contradict the filename", async () => {
  const { tick, lookup, end, open } = await setup();
  lookup.mockResolvedValue({ ...result, choices: [choice, { ...choice, filename: "Other.mkv" }] });
  const read = backend.playerState.bind(backend);
  vi.spyOn(backend, "playerState").mockImplementationOnce(async () => {
    const s = await read();
    if (s) s.tracks = s.tracks.map((t) => t.kind === "audio" ? { ...t, language: "ita" } : t);
    return s;
  });
  const player = vi.spyOn(backend, "player");
  tick();
  end();
  await vi.waitFor(() => expect(player).toHaveBeenCalledWith({ type: "play" }));
  expect(open).toHaveBeenCalledTimes(2);
  expect(player.mock.calls.map(([command]) => command.type)).toEqual(["stop", "play"]);
  expect(usePlayer.getState().episode?.audioLanguage).toBe("en");
});

it("waits for delayed audio metadata and respects cancellation before playback", async () => {
  const { tick, end } = await setup();
  const read = backend.playerState.bind(backend);
  vi.spyOn(backend, "playerState").mockImplementationOnce(async () => {
    const s = await read();
    return s && { ...s, tracks: [], audioTrack: null };
  });
  const commands = vi.spyOn(backend, "player");
  tick();
  end();
  await vi.waitFor(() => expect(usePlayer.getState().episode?.location).toBe(second));
  const loaded = await read();
  expect(loaded?.paused).toBe(true);
  await usePlayer.getState().send({ type: "stop" });
  emit(PLAYER_STATE_EVENT, loaded);
  await Promise.resolve();
  expect(commands.mock.calls.map(([command]) => command.type)).toEqual(["stop"]);
});

it("uses a single filename hint if the playing track has no language", async () => {
  const { tick, lookup, end } = await setup({ filename: "Show.S01E01.SWE.mkv" });
  const commands = vi.spyOn(backend, "player");
  const original = usePlayer.getState().snapshot!;
  tick({ tracks: original.tracks.map((t) => ({ ...t, language: null })) });
  end();
  await vi.waitFor(() => expect(usePlayer.getState().episode?.location).toBe(second));
  expect(lookup.mock.calls[0]![0].audioLanguage).toBeUndefined();
  expect(commands).not.toHaveBeenCalledWith({ type: "play" });
  expect(usePlayer.getState().snapshot?.paused).toBe(true);
});

it("lists the available language once and keeps the new episode paused if the dub changed", async () => {
  const { tick, end } = await setup();
  const commands = vi.spyOn(backend, "player");
  const read = backend.playerState.bind(backend);
  vi.spyOn(backend, "playerState").mockImplementation(async () => {
    const s = await read();
    if (s?.location === second) {
      s.tracks = s.tracks.map((t) => t.kind === "audio" ? { ...t, language: "ita" } : t);
    }
    return s;
  });
  tick();
  end();
  await vi.waitFor(() => expect(usePlayer.getState().audioReview?.language).toBe("en"));
  expect(usePlayer.getState().snapshot?.paused).toBe(true);
  expect(commands).not.toHaveBeenCalledWith({ type: "play" });
  usePlayer.getState().audioReview!.choose(1);
  await vi.waitFor(() => expect(commands).toHaveBeenLastCalledWith({ type: "play" }));
  expect(commands).toHaveBeenCalledWith({ type: "set_audio_track", id: 1 });
  expect(usePlayer.getState().audioReview).toBeUndefined();
});

it("restores the original episode language offline without arming online autoplay", async () => {
  const { lookup } = await setup();
  const snapshot = usePlayer.getState().snapshot!;
  const tracks = snapshot.tracks.map((t) =>
    t.kind === "audio" && t.id === 2 ? { ...t, language: "swe", title: "Swedish" } : t);
  const local = { ...snapshot, tracks, audioTrack: 1, position: 720, buffering: false };
  rememberTrack(local, { type: "set_audio_track", id: 2 });
  rememberTrack({ ...local, location: second }, { type: "set_audio_track", id: 1 });
  vi.spyOn(backend, "playDownload").mockResolvedValue({ location: first, start: 720 });
  vi.spyOn(backend, "playerState").mockResolvedValue(local);
  const player = vi.spyOn(backend, "player");
  try {
    await playDownloaded(42, first);
    expect(backend.playDownload).toHaveBeenCalledWith(42, true);
    await vi.waitFor(() => expect(player).toHaveBeenLastCalledWith({ type: "play" }));
    expect(player).toHaveBeenNthCalledWith(1, { type: "set_audio_track", id: 2 });
    expect(usePlayer.getState().episode).toBeNull();
    emit(PLAYER_ENDED_EVENT, { location: first, reason: "eof" });
    expect(lookup).not.toHaveBeenCalled();
  } finally {
    localStorage.clear();
  }
});

it("waits for subtitle and delay acknowledgements before handing a new episode to Cast", async () => {
  const { tick } = await setup();
  const castStart = vi.spyOn(backend, "castStart").mockResolvedValue(undefined);
  const commands = vi.spyOn(backend, "player").mockResolvedValue(undefined);
  const cast = { address: "192.168.10.5", name: "TV", quality: "auto" };
  tick({ castDevice: "TV", subtitleTrack: 2, audioDelay: -0.3, subtitleDelay: 1.4 });
  tick({ tracks: [], audioTrack: null, subtitleTrack: null, position: 1800 });
  emit(PLAYER_ENDED_EVENT, { location: first, reason: "eof", cast });
  await vi.waitFor(() => expect(commands).toHaveBeenCalledWith({ type: "set_subtitle_track", id: 2 }));
  expect(commands).toHaveBeenCalledWith({ type: "set_audio_delay", seconds: -0.3 });
  expect(commands).toHaveBeenCalledWith({ type: "set_subtitle_delay", seconds: 1.4 });
  const next = usePlayer.getState().snapshot!;
  expect(next.paused).toBe(true);
  expect(castStart).not.toHaveBeenCalled();
  emit(PLAYER_STATE_EVENT, { ...next, audioDelay: -0.3, subtitleTrack: 2 });
  await Promise.resolve();
  expect(castStart).not.toHaveBeenCalled();
  emit(PLAYER_STATE_EVENT, { ...next, audioDelay: -0.3, subtitleTrack: 2, subtitleDelay: 1.4 });
  await vi.waitFor(() => expect(castStart).toHaveBeenCalledOnce());
  expect(commands).not.toHaveBeenCalledWith({ type: "play" });
});

it("never plays an unlabelled dub on the TV when the viewer dismisses the choice", async () => {
  const { tick } = await setup();
  const start = vi.spyOn(backend, "castStart").mockResolvedValue(undefined);
  const read = backend.playerState.bind(backend);
  vi.spyOn(backend, "playerState").mockImplementation(async () => {
    const s = await read();
    if (s?.location === second) s.tracks = s.tracks.map((t) => ({ ...t, title: null, language: null }));
    return s;
  });
  const cast = { address: "192.168.10.5", name: "TV", quality: "auto" };
  tick({ castDevice: "TV" });
  emit(PLAYER_ENDED_EVENT, { location: first, reason: "eof", cast });
  await vi.waitFor(() => expect(usePlayer.getState().audioReview?.language).toBe("en"));
  usePlayer.getState().audioReview!.choose();
  await Promise.resolve();
  expect(start).not.toHaveBeenCalled();
  expect(usePlayer.getState().snapshot?.paused).toBe(true);
});

it.each(["off", "metadata", "2", "8"] as const)("respects mobile preloading policy %s", async (policy) => {
  const { lookup, warm, tick } = await setup();
  vi.spyOn(device, "isAndroid").mockReturnValue(true);
  const network = vi.spyOn(backend, "preloadWifi").mockResolvedValue(false);
  if (policy !== "off") setMobileBudget(policy);
  tick();
  await network.mock.results[0]!.value;
  if (policy === "off") {
    expect(lookup).not.toHaveBeenCalled();
    return;
  }
  await vi.waitFor(() => expect(lookup).toHaveBeenCalledOnce());
  if (policy === "metadata") expect(warm).not.toHaveBeenCalled();
  else {
    await vi.waitFor(() => expect(warm).toHaveBeenCalledWith(expect.anything(), expect.any(AbortSignal), Number(policy)));
    setMobileBudget("off");
    expect(warm.mock.calls[0]![1].aborted).toBe(true);
  }
});

it("opens the next library episode paused and matches audio and subtitles before casting", async () => {
  await setup();
  const cast = { name: "Den TV", address: "192.168.10.8", quality: "auto" as const };
  rememberReceiver(cast);
  const queue = usePlayer.getState().queue!;
  const entries = [1, 2].map(itemId => ({
    ...queue.entries[0]!, itemId, kind: "episode", location: "/series/episode-" + itemId + ".mkv",
  }));
  const before = { ...usePlayer.getState().snapshot!, location: entries[0]!.location,
    castDevice: cast.name, audioTrack: 1, subtitleTrack: 1, hasVideo: true, buffering: false,
    tracks: [{ id: 1, kind: "audio", language: "eng" }, { id: 1, kind: "subtitle", language: "swe" }] as PlaybackSnapshot["tracks"] };
  usePlayer.setState({ episode: null, queue: { ...queue, entries, current: 0 }, snapshot: before });
  const location = entries[1]!.location;
  const after = { ...before, location, castDevice: undefined, paused: true, subtitleTrack: null,
    tracks: before.tracks.map(t => ({ ...t, id: 3 })) };
  vi.spyOn(backend, "playItem").mockResolvedValue({ location, start: 0 });
  vi.spyOn(backend, "playerState").mockResolvedValue(after);
  vi.spyOn(backend, "queueState").mockResolvedValue({ ...queue, entries, current: 1 });
  const player = vi.spyOn(backend, "player").mockResolvedValue(undefined);
  const start = vi.spyOn(backend, "castStart").mockResolvedValue(undefined);
  await usePlayer.getState().playItem(2);
  expect(backend.playItem).toHaveBeenCalledWith(2, true, true);
  await vi.waitFor(() => expect(player).toHaveBeenCalledWith({ type: "set_subtitle_track", id: 3 }));
  expect(player).toHaveBeenCalledWith({ type: "set_audio_track", id: 3 });
  expect(start).not.toHaveBeenCalled();
  emit(PLAYER_STATE_EVENT, { ...after, audioTrack: 3, subtitleTrack: 3 });
  await vi.waitFor(() => expect(start).toHaveBeenCalledWith({ name: cast.name, address: cast.address }, location, "auto", true));
  expect(player).not.toHaveBeenCalledWith({ type: "play" });
});

it("opens only the selected HTTPS episode in the final five seconds and cancels on pause", async () => {
  const { lookup, tick } = await setup({ kind: "direct", torrent: false });
  lookup.mockResolvedValue({ ...result, choices: [{ ...choice, kind: "direct", torrent: false, source: "https://example.test/next.mp4" }] });
  const warm = vi.spyOn(backend, "preloadEpisode");
  tick();
  await Promise.resolve();
  expect(warm).not.toHaveBeenCalled();
  tick({ position: 1796 });
  tick({ position: 1797 });
  await vi.waitFor(() => expect(warm).toHaveBeenCalledTimes(1));
  expect(warm).toHaveBeenCalledWith(second, { kind: "direct", url: "https://example.test/next.mp4" }, expect.any(AbortSignal));
  tick({ paused: true });
  expect(warm.mock.calls[0]![2].aborted).toBe(true);
});

it("never speculates on a cloud transfer or an unrestricted mobile video", async () => {
  vi.spyOn(device, "isAndroid").mockReturnValue(true);
  vi.spyOn(backend, "preloadWifi").mockResolvedValue(false);
  setMobileBudget("8");
  const { lookup, tick, warm } = await setup({ viaDebrid: true });
  lookup.mockResolvedValue({ ...result, choices: [{ ...choice, viaDebrid: true }] });
  const open = vi.spyOn(backend, "preloadEpisode");
  tick({ position: 1796 });
  await vi.waitFor(() => expect(lookup).toHaveBeenCalledOnce());
  expect(open).not.toHaveBeenCalled();
  expect(warm).not.toHaveBeenCalled();
});

it("keeps automatic recovery inside the original episode and edition, without P2P", () => {
  const started = { ...choice, viaDebrid: true, automatic: true };
  const alternate = { ...started, source: choice.source.replace(/a{40}/, "b".repeat(40)) };
  expect(replacements(started, [
    started, { ...alternate, location: first }, { ...alternate, viaDebrid: false },
    { ...alternate, filename: "Show.S01E02.Extended.mkv" }, alternate,
  ])).toEqual([alternate]);
  expect(replacements({ ...started, automatic: false }, [alternate])).toEqual([]);
});

it.each(["rd_expired", "rd_access", "stopped", "direct", "decoder"])("waits for a durable checkpoint before replacing a playing link (%s)", async reason => {
  const { tick, end } = await setup();
  const started = { ...choice, location: first, filename: "Show.S01E01.mp4", automatic: true, torrent: false,
    kind: "direct" as const, source: "https://example.test/first.mp4" };
  const alternate = { ...started, source: "https://other.test/first.mp4" };
  await playCatalogueStream(started, new AbortController().signal, undefined, true, [alternate]);
  const open = vi.spyOn(backend, "playStream").mockResolvedValue({ location: first, start: 720 });
  const commands = vi.spyOn(backend, "player");
  tick({ position: 720, paused: false, audioTrack: 1 });
  if (reason === "direct") vi.spyOn(backend, "checkPlaySource").mockRejectedValueOnce(new Error("addon_source"));
  const message = ["direct", "decoder"].includes(reason) ? "loading failed" : reason === "stopped" ? "rd_expired" : reason;
  emit(PLAYER_ERROR_EVENT, { location: first, message });
  end("error");
  expect(open).not.toHaveBeenCalled();
  if (reason === "stopped") await usePlayer.getState().send({ type: "stop" });
  emit("player://failed-checkpoint", { location: first, position: 720 });
  if (reason === "rd_expired" || reason === "direct") {
    await vi.waitFor(() => expect(open).toHaveBeenCalledTimes(1));
    expect(open.mock.calls[0]![1]).toBe(alternate.source);
    expect(open.mock.calls[0]![5]).toBe(true);
    await vi.waitFor(() => expect(commands).toHaveBeenCalledWith({type: "play"}));
  } else {
    await Promise.resolve();
    expect(open).not.toHaveBeenCalled();
  }
});
