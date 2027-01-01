import { afterEach, describe, expect, it, vi } from "vitest";
import { parseStreams } from "./openStreams";
import { backend } from "./backend";
import { cloudSourceKey, openCatalogueStream, permanentSource, sameSource } from "./savedStreams";

afterEach(() => vi.restoreAllMocks());

describe("saved sources", () => {
  it.each([
    "http://127.0.0.1:8080/t/token/1/0/movie.mp4",
    "https://cdn.example/movie.mp4?token=short-lived",
    "https://user:password@cdn.example/movie.mp4",
  ])("retains the catalogue identity alone for %s", (url) => {
    const stream = parseStreams([{ url }]).streams[0]!;
    expect(permanentSource(stream, true)).toBeNull();
  });

  it("limits playback verification to one file without keeping tracker credentials", () => {
    const hash = "b".repeat(40);
    const url = "magnet:?xt=urn:btih:" + hash + "&tr=private&so=";
    const key = (n: number) => cloudSourceKey({ kind: "torrent", url: url + n });
    expect(key(0)).toBe(hash + "/0");
    expect(key(1)).not.toBe(key(0));
  });

  it("distinguishes two files in a single torrent", () => {
    const url = "https://archive.org/download/sample/sample_archive.torrent";
    const stream = parseStreams([{ url, title: "first.mp4" }]).streams[0]!;
    const saved = { ...stream, title: "Film", location: "kinora-stream://v1/test/movie/1", year: null, poster: null, source: permanentSource(stream, true) };
    expect(saved.source).toBe(url);
    expect(sameSource(saved, stream)).toBe(true);
    expect(sameSource(saved, { ...stream, filename: "second.mp4" })).toBe(false);
  });
});

it.each(["back", "load error"])("retires an unclaimed torrent URL after %s", async (reason) => {
  const request = new AbortController();
  const url = "http://127.0.0.1:8080/t/token/1/0/movie.mp4";
  vi.spyOn(backend, "streamPluginTorrent").mockImplementation(async () => {
    if (reason === "back") request.abort();
    return { url, filename: "movie.mp4", size: 100000 };
  });
  const play = vi.spyOn(backend, "playStream").mockRejectedValue(new Error("load error"));
  const retire = vi.spyOn(backend, "retireStreamTorrent").mockResolvedValue();
  const start = openCatalogueStream({
    location: "kinora-stream://v1/demo/movie/title", source: "magnet:?xt=urn:btih:" + "a".repeat(40),
    torrent: true, filename: "movie.mp4", title: "Test", year: null, images: [], kind: "torrent", quality: "720p",
  }, request.signal);
  if (reason === "back") {
    await expect(start).resolves.toBeUndefined();
    expect(play).not.toHaveBeenCalled();
  } else {
    await expect(start).rejects.toThrow("load error");
  }
  expect(retire).toHaveBeenCalledExactlyOnceWith(url);
});

it.each(["tt1234567:1:3", "tt1234567:2:2", "tt1234567", "tt7654321:1:2"])(
  "rejects a stale add-on identity %s before touching the player or history", async (video) => {
    const play = vi.spyOn(backend, "stremioPlay");
    const start = openCatalogueStream({
      location: "kinora-stream://v1/demo/series/tt1234567/1/2", source: "stremio:source",
      stremio: { kind: "stremio", addon: "id", video, key: "key", filename: "file.mp4", cached: true },
      torrent: false, filename: "file.mp4", title: "Test", year: null, images: [], kind: "direct", quality: "720p",
    }, new AbortController().signal);
    await expect(start).rejects.toThrow("different episode");
    expect(play).not.toHaveBeenCalled();
  },
);

it("retires the resolved torrent before autoplay if its actual file contradicts the hint", async () => {
  const url = "http://127.0.0.1:8080/t/one/1/0/clip.mkv";
  vi.spyOn(backend, "streamPluginTorrent").mockResolvedValue({ url, filename: "Show.S01E03.mkv", size: 100000 });
  const play = vi.spyOn(backend, "playStream");
  const retire = vi.spyOn(backend, "retireStreamTorrent").mockResolvedValue();
  await expect(openCatalogueStream({
    location: "kinora-stream://v1/demo/series/123/1/2", autoplay: true, source: "magnet:?xt=urn:btih:" + "a".repeat(40),
    filename: "Show.S01E02.mkv", title: "Series", year: null, images: [], kind: "torrent", torrent: true, quality: "720p",
  }, new AbortController().signal)).rejects.toThrow(/different episode/);
  expect(play).not.toHaveBeenCalled();
  expect(retire).toHaveBeenCalledWith(url);
});
