import { describe, expect, it } from "vitest";
import { airDay, localDay, releaseDate, upcoming } from "./episodeDates";
import { nextEpisode } from "./streamEpisodes";
import { readShow, reconcileShow, remaining, schedule, seriesKey, streamedEpisodes, streamShow } from "./seriesCalendar";
import { picks } from "@/hooks/useFollowedCards";

const location = "kinora-stream://v1/demo/series/tt1234567";
const show = streamShow({ title: "Test show", location, year: 2026, poster: "https://example.test/a.jpg" });
const first = { id: "1", title: "First", season: 1, episode: 1, released: "2026-03-29" };
const second = { id: "2", title: "Second", season: 1, episode: 2, released: "2026-04-04T22:30:00Z" };
const special = { id: "0", title: "Bonus", season: 0, episode: 1 };
const third = { id: "3", title: "New season", season: 2, episode: 1 };
const before = new Date("2026-04-04T22:29:59Z");
const after = new Date("2026-04-04T22:30:00Z");

describe("air dates", () => {
  it("uses local days, valid leap dates and explicit time zones", () => {
    expect(releaseDate("2028-02-29")).toBe("2028-02-29");
    expect(releaseDate("2026-02-29")).toBeUndefined();
    expect(releaseDate("2026-01-19T13:00")).toBeUndefined();
    expect(releaseDate("2026-01-19T22:33:44.123+01:00")).toBeDefined();
    expect(releaseDate(12345)).toBeUndefined();
    expect(airDay(first.released)).toBe(first.released);
    expect(airDay(second.released)).toBe(localDay(after));
    expect(upcoming(first, new Date(2026, 2, 28, 23, 59))).toBe(true);
    expect(upcoming(first, new Date(2026, 2, 29))).toBe(false);
    expect(upcoming(second, before)).toBe(true);
    expect(upcoming(second, after)).toBe(false);
  });

  it("blocks an unaired episode without skipping ahead to another season or a special", () => {
    expect(nextEpisode([first, { ...second, released: "2999-01-01" }, third, special], first)).toBeUndefined();
    expect(nextEpisode([first, { ...second, released: "2001-01-01" }, third, special], first)?.id).toBe("2");
  });
});

describe("followed shows", () => {
  it("deduplicates editions, keeps specials last and counts only unwatched available episodes", () => {
    const episodes = streamedEpisodes([second, special, first, { ...first, id: "another" }], new Set(["1/1"]));
    const { show: baseline, arrived } = reconcileShow(show, episodes, undefined, before)!;
    expect(arrived).toBe(0);
    expect(baseline.episodes.map(e => e.title)).toEqual(["First", "Second", "Bonus"]);
    expect(remaining(baseline, before)).toMatchObject([{ title: "Bonus" }]);
    expect(remaining(baseline, after)).toMatchObject([{ title: "Second" }, { title: "Bonus" }]);
    expect(schedule([baseline], "2026-04").map(e => e.day)).toEqual([localDay(after)]);
    expect(schedule([baseline]).map(e => e.episode.title)).toEqual(["First", "Second"]);
  });

  it("does not flood on first follow or on rechecking the same schedule", () => {
    const baseline = reconcileShow(show, [first, second], undefined, before)!.show;
    const update = reconcileShow(show, [first, second, third], { ...baseline, notify: true }, after)!;
    expect(update.arrived).toBe(2);
    expect(update.show.episodes.filter(e => e.unread).map(e => e.title)).toEqual(["Second", "New season"]);
    const duplicate = reconcileShow(show, [first, { ...second, watched: true }, third], update.show, after)!;
    expect(duplicate.arrived).toBe(0);
    expect(duplicate.show.episodes.filter(e => e.unread)).toMatchObject([{ title: "New season" }]);
    expect(reconcileShow(show, [], duplicate.show, after)).toBeUndefined();
    expect(reconcileShow({ ...show, source: { kind: "library", id: 1, libraryId: 1 } }, [first], baseline)).toBeUndefined();
  });

  it("keeps identifiers separate by server and discards malformed rows and private URLs", () => {
    const source = { kind: "library" as const, id: 1, libraryId: 3 };
    expect(seriesKey(source)).not.toBe(seriesKey({ ...source, server: 1 }));
    const raw = { ...show, poster: "https://a.example.test/?token=do-not-store", url: "do-not-store",
      episodes: [{ ...first, url: "do-not-store" }, null, { ...second, episode: -2 }] };
    const safe = readShow(raw)!;
    expect(safe.episodes).toHaveLength(1);
    expect(JSON.stringify(safe)).not.toContain("do-not-store");
    for (const id of ["https://example.test", location + "/1/2", location + "%2Fdata", location + "?key=secret"]) {
      expect(readShow({ ...raw, source: { kind: "stream", location: id } })).toBeUndefined();
    }
    expect(readShow({ ...raw, source, poster: "../../private" })?.poster).toBeNull();
    expect(readShow({ ...raw, source: { ...source, id: -1 } })).toBeUndefined();
  });

  it("offers the first unwatched item, ranked by latest arrival, with no request for future episodes", () => {
    const data = [{ ...first, watched: true }, { ...second, released: "2000-01-01", itemId: 40 }, { ...third, itemId: 41 }];
    const stream = reconcileShow(show, data)!.show;
    const library = reconcileShow({ ...show, source: { kind: "library", id: 1, libraryId: 2, server: 3 } }, data)!.show;
    const future = reconcileShow({ ...show, source: { kind: "library", id: 1, libraryId: 2 } }, [{ ...first, itemId: 1, released: "2999-09-11" }])!.show;
    const { sources, streams } = picks([stream, library, future]);
    expect(streams).toMatchObject([{ kind: "stream", stream: { location, episode: { season: 1, episode: 2 } } }]);
    expect([...sources]).toEqual([[3, [40]]]);
  });
});
