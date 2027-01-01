import { beforeEach, expect, it } from "vitest";
import { orderedSources, safeEpisodeFile, savedOrder, saveOrder } from "./sourceOrder";
import type { AddonStream } from "./openStreams";

beforeEach(() => localStorage.clear());

it("keeps all sources, leaves ties stable and sorts unknown sizes last", () => {
  const sources = [
    { filename: "A", kind: "torrent" }, { filename: "B", kind: "torrent", size: 2 },
    { filename: "C", kind: "direct", size: 1 }, { filename: "D", kind: "direct", size: 2 },
  ] as AddonStream[];
  const cached = (s: AddonStream) => s.filename === "B";
  expect(savedOrder()).toBe("default");
  saveOrder("size");
  expect(orderedSources(sources, savedOrder(), cached).map((s) => s.filename)).toEqual(["C", "B", "D", "A"]);
  expect(orderedSources(sources, "cached", cached)[0]?.filename).toBe("B");
  expect(orderedSources(sources, "https", cached)[0]?.filename).toBe("C");
  expect(sources[0]?.filename).toBe("A");
});

const sample = { url: "https://example.test/film.mp4", container: "", quality: "", sourceLabel: "Example" };

it("excludes wrong episodes and puts language before resolution and cache status", () => {
  const files = ["Show.S01E03.Swedish.2160p", "Show.S01E02.English.4K", "Show.1x02.Swedish.720p"]
    .map((filename) => ({ ...sample, filename, kind: "direct" as const }));
  for (const order of ["original", "fast", "battery"] as const) {
    expect(orderedSources(files, order, s => s === files[1], {
      episode: { season: 1, episode: 2 }, language: "swe",
    })).toEqual([files[2], files[1]]);
  }
});

it("changes the suggestion when switching from original quality to fast start or battery saving", () => {
  const files = [{ ...sample, filename: "film.4K.Remux.mkv", kind: "torrent", size: 8000 },
    { ...sample, filename: "film.720p.mp4", kind: "direct", size: 700 }] satisfies AddonStream[];
  const top = (order: "original" | "fast" | "battery") => orderedSources(files, order, () => false)[0];
  expect(top("original")).toBe(files[0]);
  expect(top("fast")).toBe(files[1]);
  expect(top("battery")).toBe(files[1]);
});

it("prefers declared spoken audio over names and never promotes Swedish subtitles as a dub", () => {
  const files = [
    { ...sample, filename: "Swedish.mkv", audioLanguages: ["eng"] },
    { ...sample, filename: "Film.Svenska.Undertexter.mkv" },
    { ...sample, filename: "English.mkv", audioLanguages: ["swe"] },
  ] as AddonStream[];
  expect(orderedSources(files, "default", () => false, { language: "sv" }))
    .toEqual([files[2], files[1], files[0]]);
});

it("rejects conflicting and ambiguous markers during ordinary autoplay and retries", () => {
  const episode = { season: 2, episode: 3 };
  for (const bad of ["Show.S02E03E04", "Show.S02E03-05", "Season 2 Episode 4", "S02E03.S01E03", "Show_1x03"]) {
    expect(safeEpisodeFile("S02E03", "https://example.test/" + encodeURIComponent(bad), "", episode)).toBe(false);
    expect(safeEpisodeFile(bad, "", "S02E03", episode)).toBe(false);
    expect(safeEpisodeFile("S02E03", "", bad, episode)).toBe(false);
  }
  expect(safeEpisodeFile("Show.S02E03.x265-1080p", "https://example.test/play?token=S01E01", "2x03", episode)).toBe(true);
});
