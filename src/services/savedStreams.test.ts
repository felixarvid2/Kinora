import { describe, expect, it } from "vitest";
import { parseStreams } from "./openStreams";
import { permanentSource, sameSource } from "./savedStreams";

describe("saved sources", () => {
  it.each([
    "http://127.0.0.1:8080/t/token/1/0/movie.mp4",
    "https://cdn.example/movie.mp4?token=short-lived",
    "https://user:password@cdn.example/movie.mp4",
  ])("retains the catalogue identity alone for %s", (url) => {
    const stream = parseStreams([{ url }]).streams[0]!;
    expect(permanentSource(stream, true)).toBeNull();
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
