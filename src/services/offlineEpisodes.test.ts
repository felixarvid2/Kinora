import { afterEach, expect, it, vi } from "vitest";
import type { Download } from "@/types/api";
import { backend } from "./backend";
import { cleanupFinished, offlineTracks, queueFollowing, setCleanup } from "./offlineEpisodes";
import * as episodes from "./streamEpisodes";
import type { Selection } from "./savedStreams";

afterEach(() => {
  vi.restoreAllMocks();
  localStorage.clear();
});

const base = "kinora-stream://v1/demo/series/show/1/";
const file = (n: number, language = "Swedish"): Selection => ({
  location: base + n, title: "Episode " + n, filename: "Show.S01E0" + n + "." + language + ".mkv",
  kind: "direct", torrent: false, images: [], quality: "720p", year: null,
  source: "https://example.test/" + n + language + ".mkv",
});
const tracks = { audio: { language: "sv", forced: false, sdh: false }, subtitle: null, audioDelay: 0.3 };

it("skips seen episodes, existing copies, incompatible dubs and temporary links, keeping the track choices", async () => {
  vi.spyOn(backend, "streamProgress").mockResolvedValue([{ location: base + 2, positionMs: 0, durationMs: null, watched: true }]);
  vi.spyOn(backend, "downloads").mockResolvedValue([{ streamLocation: base + 3 } as Download]);
  const add = vi.spyOn(backend, "downloadStream").mockResolvedValue({ id: 8 } as Download);
  const resolve = vi.spyOn(episodes, "resolveNextEpisode").mockImplementation(async (cursor) => {
    const n = Number(cursor.location.slice(-1)) + 1;
    const { title, location, source } = file(n);
    return { title, location, choices: [file(n, "German"), { ...file(n), source: source + "?secret=2" }, file(n)] };
  });
  expect(await queueFollowing(file(1), new AbortController().signal, 1, tracks)).toBe(1);
  expect(resolve).toHaveBeenCalledTimes(3);
  expect(add).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ location: base + 4 }), file(4).source);
  expect(offlineTracks(8, base + 4)).toEqual(tracks);
  expect(offlineTracks(8, base + 5)).toBeUndefined();
  expect(JSON.stringify(localStorage)).not.toContain("secret=2");
});

it("never queues another series or switches from cloud to peers", async () => {
  vi.spyOn(backend, "streamProgress").mockResolvedValue([]);
  vi.spyOn(backend, "downloads").mockResolvedValue([]);
  const resolve = vi.spyOn(episodes, "resolveNextEpisode").mockResolvedValue({
    title: "Wrong", location: base.replace("show", "other") + 2, choices: [file(2)],
  });
  const signal = new AbortController().signal;
  expect(await queueFollowing({ ...file(1), viaDebrid: true }, signal)).toBe(0);
  expect(resolve).not.toHaveBeenCalled();
  expect(await queueFollowing(file(1), signal)).toBe(0);
});

it("removes a finished matching episode only after opt-in", async () => {
  const remove = vi.spyOn(backend, "removeDownload").mockResolvedValue();
  vi.spyOn(backend, "downloads").mockResolvedValue([{ id: 8, streamLocation: base + 4, travel: true, status: "done" } as Download]);
  await cleanupFinished(8, base + 4);
  setCleanup(true);
  await cleanupFinished(8, base + 1);
  expect(remove).not.toHaveBeenCalled();
  await cleanupFinished(8, base + 4);
  expect(remove).toHaveBeenCalledExactlyOnceWith(8);
  vi.mocked(backend.downloads).mockResolvedValue([{id:9, streamLocation:base + 5, status:"done", travel:false} as Download]);
  await cleanupFinished(9, base + 5);
  expect(remove).toHaveBeenCalledTimes(1);
});
