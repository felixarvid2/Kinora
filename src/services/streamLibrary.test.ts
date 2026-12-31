import { describe, expect, it } from "vitest";
import type { StreamActivity } from "@/types/api";
import { combineLibrary, consumeQuickPlay, libraryStreams, quickPlay } from "./streamLibrary";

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

it("offers the first episode on a pinned show before playback and only starts once per click", async () => {
  const [entry] = await libraryStreams([title], {
    playback: [], catalogue: [{ ...title, episodes: [[1, 2], [1, 1]] }],
  }, null);
  expect(entry?.episode).toEqual({ season: 1, episode: 1 });
  const click = quickPlay(entry!);
  expect(consumeQuickPlay({ ...click, location: "another" })).toBe(false);
  expect(consumeQuickPlay(click)).toBe(true);
  expect(consumeQuickPlay(click)).toBe(false);
});

it("only folds an unambiguous title, kind and year into a dual-source card", () => {
  const show = { id: 1, title: " SERIES ", kind: "show" as const, year: 2026 };
  const remake = { ...show, id: 2, year: 2005 };
  const movie = { ...show, id: 3, kind: "movie" as const };
  const result = combineLibrary([show, remake, movie], [title]);
  expect(result.linked[0]?.localId).toBe(1);
  expect(result.items).toEqual([remake, movie]);
  expect(combineLibrary([show], [title, title]).items).toEqual([show]);
  const second = { ...show, id: 8 };
  expect(combineLibrary([show, second], [title]).items).toEqual([show, second]);
  const library = [show, movie, remake];
  expect(combineLibrary(library, []).items).toBe(library);
  expect(combineLibrary([show], [{ ...title, year: null }]).items).toEqual([show]);
});
