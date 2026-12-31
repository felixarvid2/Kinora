import { afterEach, expect, it, vi } from "vitest";
import { backend } from "./backend";
import { profileKey } from "@/lib/profile";
import { seed } from "@/test/app";
import { items } from "./mockLibrary";
import { setMockStreamPlugin } from "./mockPlugins";
import { fetchShow } from "./refreshShows";
import * as loading from "./refreshShows";
import { checkAirDates, clearAlerts, forgetShow, getShow, readFollows, refreshLibraryEpisode,
  refreshShows, saveShow, setAlerts, syncWatched, useFollows, cancelRefreshes } from "./followedShows";
import { libraryShow, remaining, streamShow, seriesKey } from "./seriesCalendar";

const location = "kinora-stream://v1/demo/series/tt1234567";
const show = streamShow({ title: "Test show", location, year: 2026, poster: null });
const first = { title: "First", season: 1, episode: 1, released: "2026-03-29" };
const second = { title: "Second", season: 1, episode: 2, released: "2026-04-04T22:30:00Z" };
const before = new Date("2026-04-04T22:29:59Z");
const after = new Date("2026-04-04T22:30:00Z");
const key = profileKey("kinora.followedShows.v1");

afterEach(() => {
  cancelRefreshes();
  for (const s of useFollows.getState().shows) forgetShow(seriesKey(s.source));
  useFollows.setState({ shows: [], pending: [], failed: [] });
  localStorage.clear();
  setMockStreamPlugin(null);
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("persists one alert when a known premiere airs offline and adds it to the playable catalogue then", async () => {
  const update = vi.spyOn(backend, "rememberStreamCatalogue");
  expect(saveShow(show, [first, second], "follow", before)).toBe(true);
  expect(saveShow(show, [first, second], "follow", before)).toBe(false);
  expect(update).toHaveBeenLastCalledWith(expect.objectContaining({ episodes: [[1, 1]] }));
  setAlerts(location, true);
  checkAirDates(before);
  expect(readFollows()[0]?.episodes.some(ep => ep.unread)).toBe(false);
  checkAirDates(after);
  checkAirDates(after);
  expect(update).toHaveBeenCalledTimes(2);
  expect(update).toHaveBeenLastCalledWith(expect.objectContaining({ episodes: [[1, 1], [1, 2]] }));
  expect(readFollows()[0]?.checkedAt).toBe(before.getTime());
  expect(readFollows()[0]?.episodes.filter(ep => ep.unread)).toMatchObject([{ title: "Second" }]);
  await backend.setStreamWatched(location, [[1, 2]], true);
  await syncWatched(location + "/1/2");
  expect(readFollows()[0]?.episodes[1]).toMatchObject({ watched: true });
  expect(readFollows()[0]?.episodes[1]?.unread).toBeUndefined();
  await backend.setStreamWatched(location, [[1, 2]], false);
  await syncWatched(location);
  expect(getShow(location)?.episodes[1]?.watched).toBe(false);
});

it("keeps a local copy on refresh failure, honours offline settings and retries only on request", async () => {
  const fetch = vi.spyOn(loading, "fetchShow").mockRejectedValue(new Error("network down"));
  saveShow(show, [first], "follow", new Date(0));
  setAlerts(location, true);
  await refreshShows("auto", false, true);
  await refreshShows("auto", true, false);
  expect(fetch).not.toHaveBeenCalled();
  await refreshShows("auto", true, true);
  await refreshShows("auto", true, true);
  expect(fetch).toHaveBeenCalledTimes(1);
  expect(useFollows.getState().failed).toEqual([location]);
  expect(readFollows()[0]?.episodes).toHaveLength(1);
  fetch.mockResolvedValue({ info: show, episodes: [first, { ...second, season: 2, episode: 1, released: "2000-01-01" }] });
  await refreshShows("manual", true, true);
  expect(useFollows.getState().failed).toEqual([]);
  expect(readFollows()[0]?.episodes[1]).toMatchObject({ season: 2, unread: true });
  clearAlerts();
  await refreshShows("manual", true, true);
  expect(readFollows()[0]?.episodes[1]?.unread).toBeUndefined();
  expect(fetch).toHaveBeenCalledTimes(3);
});

it("cancels work on unfollow and cannot resurrect the removed series", async () => {
  let finish!: () => void;
  const fetch = vi.spyOn(loading, "fetchShow").mockImplementation(() =>
    new Promise(resolve => { finish = () => resolve({ info: show, episodes: [first, second] }); }));
  saveShow(show, [first], "follow");
  const task = refreshShows("manual", true, true);
  await vi.waitFor(() => expect(fetch).toHaveBeenCalledOnce());
  expect(useFollows.getState().pending).toEqual([location]);
  forgetShow(location);
  expect(fetch.mock.calls[0]![1].aborted).toBe(true);
  finish();
  await task;
  expect(readFollows()).toHaveLength(0);
  expect(saveShow(show, [first], "refresh")).toBe(false);
  expect(useFollows.getState().pending).toEqual([]);
});

it("handles an unreadable or full profile store without losing another profile's shows", () => {
  localStorage.setItem("another." + key, "[]");
  localStorage.setItem(key, "not json");
  expect(readFollows()).toEqual([]);
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => { throw new DOMException("Full", "QuotaExceededError"); });
  expect(saveShow(show, [first], "follow")).toBe(false);
  expect(getShow(location)).toBeUndefined();
  expect(localStorage.getItem("another." + key)).toBe("[]");
});

it("reads all library seasons in bulk, updates watched counts and discovers new files after a scan offline", async () => {
  await seed("tv");
  const item = items.find(row => row.title === "Northern Lights")!;
  const info = libraryShow(item);
  const id = seriesKey(info.source);
  const old = await fetchShow(info, new AbortController().signal);
  expect(old.episodes).toHaveLength(12);
  saveShow(info, old.episodes, "follow");
  expect(remaining(getShow(id)!)).toHaveLength(10);
  const next = remaining(getShow(id)!)[0]!;
  await backend.setWatched(next.itemId!, true);
  await refreshLibraryEpisode(next.itemId!);
  expect(remaining(getShow(id)!)).toHaveLength(9);
  const original = items.find(row => row.id === next.itemId)!;
  items.push({ ...original, watched: false, id: 15000, episodeNumber: 7, releaseDate: "2024-06-17" });
  await refreshShows("scan", false, false);
  expect(remaining(getShow(id)!)).toHaveLength(10);
  expect(getShow(id)?.episodes.find(e => e.itemId === 15000)?.released).toBe("2024-06-17");
});

it("uses the same server and library for each request and refuses a different show", async () => {
  await seed("tv");
  const row = items.find(r => r.title === "Northern Lights")!;
  const details = await backend.itemDetail(row.id);
  vi.spyOn(backend, "remoteItem").mockResolvedValue(details);
  const calls = vi.spyOn(backend, "remoteItems").mockImplementation(async (_id, query) => ({
    server: { id: 34, name: "Library", url: "https://example.test", username: "A", createdAt: 0, streamMaxHeight: null },
    items: await backend.listItems(query), total: null,
  }));
  const info = libraryShow(row, 34);
  const result = await fetchShow(info, new AbortController().signal);
  expect(result.episodes).toHaveLength(12);
  expect(calls.mock.calls.map(([id]) => id)).toEqual([34, 34, 34]);
  await expect(fetchShow(libraryShow({ ...row, libraryId: 99 }, 34), new AbortController().signal)).rejects.toThrow("unavailable");
});

it("validates the manifest and title before applying background provider updates", async () => {
  const fetch = vi.fn(async (url: string) => new Response(JSON.stringify(url.includes("manifest")
    ? { id: "another", name: "Other", version: "1.0", types: ["series"], resources: ["meta"], catalogs: [] }
    : { meta: { type: "series", name: "Another", id: "wrong" } })));
  vi.stubGlobal("fetch", fetch);
  await expect(fetchShow(show, new AbortController().signal)).rejects.toThrow();
  expect(fetch).toHaveBeenCalledTimes(1);
  setMockStreamPlugin({ id: "demo", name: "Demo", description: "", version: "1.0" },
    'var KinoraOpenStreamsPlugin = { create: () => ({ manifest: () => ({id:"demo"}), meta: async () => ({meta:{id:"other",name:"Wrong",type:"series"}}) }) };');
  await expect(fetchShow(show, new AbortController().signal)).rejects.toThrow("Unexpected series");
});
