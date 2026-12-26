import { afterEach, expect, it, vi } from "vitest";
import { backend, PLAYER_ENDED_EVENT, PLAYER_STATE_EVENT, QUEUE_EVENT } from "@/services/backend";
import { emit } from "@/services/mock";
import * as episodes from "@/services/streamEpisodes";
import type { Selection } from "@/services/savedStreams";
import type { PlaybackSnapshot } from "@/types/api";
import { usePlayer } from "./player";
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
  usePlayer.setState({ episode: null, upcoming: null });
  vi.restoreAllMocks();
});

async function setup(context: Partial<episodes.EpisodeContext> = {}) {
  await backend.playStream(first, "https://example.test/first.mp4", "First");
  await useSettings.getState().load();
  off = await usePlayer.getState().connect();
  usePlayer.setState({ episode: { ...choice, location: first, ...context } });
  const lookup = vi.spyOn(episodes, "resolveNextEpisode").mockResolvedValue(result);
  const warm = vi.spyOn(backend, "preloadStreamTorrent");
  const open = vi.spyOn(backend, "streamPluginTorrent");
  const state = usePlayer.getState().snapshot!;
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

it("prepares Cast metadata without opening a second torrent and hands the next episode to the TV", async () => {
  const { lookup, warm, tick } = await setup();
  const cast = { address: "192.168.10.5", name: "TV", quality: "auto" };
  const local = vi.spyOn(backend, "playStream");
  const start = vi.spyOn(backend, "castStart").mockResolvedValue(undefined);
  tick({ castDevice: "TV", cacheSeconds: 0 });
  await vi.waitFor(() => expect(lookup).toHaveBeenCalledOnce());
  expect(warm).not.toHaveBeenCalled();
  emit(PLAYER_ENDED_EVENT, { location: first, reason: "eof", cast });
  await vi.waitFor(() => expect(usePlayer.getState().episode?.location).toBe(second));
  emit(PLAYER_STATE_EVENT, { ...usePlayer.getState().snapshot, location: second, hasVideo: true, paused: false, idle: false, buffering: false });
  await vi.waitFor(() => expect(start).toHaveBeenCalledWith({ name: "TV", address: cast.address }, second, "auto", true));
  expect(local.mock.calls.at(-1)?.[5]).toBe(true);
  expect(lookup).toHaveBeenCalledOnce();
});
