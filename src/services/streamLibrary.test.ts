import { describe, expect, it } from "vitest";
import type { StreamActivity } from "@/types/api";
import { libraryStreams } from "./streamLibrary";

const location = "kinora-stream://v1/addon/series/test%2F1";
const title = { location, title: "Series", year: 2026, poster: null };
const watched = (id: string) => ({
  location: location + "/" + id, title: "Series · S01E01 · Pilot",
  watched: true, positionMs: 0, durationMs: null,
});

describe("stream library", () => {
  it("counts unique episodes across seasons and retains unfinished rewatches", async () => {
    const activity: StreamActivity = {
      playback: [watched("1/1"), watched("1/2"), watched("2/3")],
      catalogue: [{ ...title, episodes: [[1, 1], [1, 2], [1, 2], [2, 1]] }],
    };
    expect(await libraryStreams([], activity, null)).toMatchObject([
      { location, completed: 2, total: 3, episode: { season: 2, episode: 1 } },
    ]);
    activity.playback.push(watched("2/1"));
    expect(await libraryStreams([], activity, null)).toEqual([]);
    expect(await libraryStreams([title], activity, null)).toMatchObject([{ location, automatic: false }]);
    activity.playback[0]!.positionMs = 1740000;
    expect(await libraryStreams([], activity, null)).toMatchObject([
      { location, episode: { season: 1, episode: 1 }, resume: { positionMs: 1740000 } },
    ]);
  });

  it("keeps older series history until its episode list can be checked and ignores unrelated URLs", async () => {
    const activity: StreamActivity = {
      playback: [watched("1/1"), { ...watched("1/1"), location: "https://example.test/1/1" }],
      catalogue: [],
    };
    expect(await libraryStreams([], activity, null)).toMatchObject([
      { location, title: "Series", watchedWithoutCatalogue: [location + "/1/1"] },
    ]);
  });
});
