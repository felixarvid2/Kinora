import { expect, it, vi } from "vitest";
import { matchesRelease, rememberStream, streamSuggestions, subtitleContext } from "./subtitleMatch";

const query = { title: "Test", year: null, season: null, episode: null, fileName: "proxy", languages: [] };

it("uses the actual selected file and series ID only for the current stream", async () => {
  rememberStream({ location: "stream", title: "Show", filename: "Folder\\Show.S01E02.1080p.mkv",
    season: 1, episode: 2, imdbId: "tt1234567", size: 34567 });
  const search = vi.fn().mockResolvedValue({ subtitles: [{}] });
  await streamSuggestions(search, subtitleContext(query, "stream"));
  expect(search).toHaveBeenCalledWith(expect.objectContaining({ type: "series", title: "Show",
    filename: "Show.S01E02.1080p.mkv", imdbId: "tt1234567", videoSize: 34567, season: 1, episode: 2 }));
  expect(subtitleContext(query, "different")).toEqual(query);
});

it("removes encoded folders and falls back without filename", async () => {
  const q = subtitleContext({ ...query, fileName: "private%2FTest%20Film.mkv" }, "http://localhost/t");
  expect(q.fileName).toBe("Test Film.mkv");
  const search = vi.fn().mockResolvedValueOnce({ subtitles: [] }).mockResolvedValueOnce({ subtitles: [1] });
  expect(await streamSuggestions(search, q)).toEqual({ subtitles: [1] });
  expect(search.mock.calls[1]![0]).not.toHaveProperty("filename");
});

it("matches normalized release names but distinguishes cuts", () => {
  expect(matchesRelease("Film.2021.1080p.mkv", "swe · Film 2021 1080p.srt")).toBe(true);
  expect(matchesRelease("Film.2021.1080p.mkv", "swe · Film 2021 Extended 1080p.srt")).toBe(false);
});
