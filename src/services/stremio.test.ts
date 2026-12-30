import { afterEach, expect, it, vi } from "vitest";
import { backend } from "./backend";
import { asStream, videoIdFor } from "./stremio";
import { permanentSource, replaySelection } from "./savedStreams";
import { resolveNextEpisode } from "./streamEpisodes";
import { defaults, savePlayPreferences } from "./playPreferences";
import { streamLocation } from "./streamResume";
import { DEFAULT_ADDON_URL } from "./openStreams";

afterEach(() => {
  localStorage.clear();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

const addon = { id: "provider", name: "Test", host: "test.example", types: ["movie", "series"], torrentio: false };
const series = {
  id: "tt1234567", type: "series", name: "Sample",
  videos: [1, 2].map((episode) => ({ id: "episode" + episode, season: 2, episode, title: "Test" })),
};
const cached = {
  key: "abc", name: "[RD+] Test\n1080p", title: "", filename: "Sample.mkv",
  size: 1000000000, hash: null, fileIdx: null, cached: true,
};

it("queries movies and episodes by IMDb ID and never sends an unrelated private catalogue ID", () => {
  const film = { ...series, type: "movie" };
  expect(videoIdFor(film, null, null)).toBe("tt1234567");
  expect(videoIdFor(series, null, series.videos[1]!)).toBe("tt1234567:2:2");
  expect(videoIdFor({ ...film, id: "private" }, null, null)).toBeUndefined();
  expect(videoIdFor({ ...film, id: "private" }, { ...film, id: "private", externalUrl: "https://imdb.com.fake.test/title/tt1234567" }, null)).toBeUndefined();
});

it("retains a zero file index for a season pack and excludes private links from bookmarks", () => {
  const hash = "b".repeat(40);
  const local = asStream(addon, "tt1234567:2:1", { ...cached, hash, fileIdx: 0, cached: false });
  expect(local.url).toBe("magnet:?xt=urn:btih:" + hash + "&so=0");
  expect(local.stremio).toBeUndefined();
  const result = asStream(addon, "tt1234567:2:1", cached);
  expect(permanentSource(result, true)).toBeNull();
  expect(result.quality).toBe("1080p");
});

it("resumes a cloud selection by identity and restricts autoplay to cached HTTPS on the chosen add-on", async () => {
  const location = streamLocation("test", series, series.videos[0]!);
  const current = asStream(addon, "tt1234567:2:1", cached);
  const replay = await replaySelection(location, current.stremio!, "Test");
  expect(replay).toMatchObject({ kind: "direct", addonId: addon.id, torrent: false, stremio: current.stremio });
  vi.stubGlobal("fetch", vi.fn(async () => Response.json({ id: "test", name: "Test", version: "1", catalogs: [] })));
  vi.spyOn(backend, "stremioList").mockResolvedValue([addon]);
  const lookup = vi.spyOn(backend, "stremioStreams").mockResolvedValue([
    { ...cached, hash: "b".repeat(40), cached: false, fileIdx: 1 },
    { ...cached, cached: false, filename: "Sample.S02E02.SWE.mkv" },
    { ...cached, key: "other", filename: "Sample.S02E02.ITA.mkv" },
    { ...cached, key: "next", filename: "Sample.S02E02.SWE.mkv" },
  ]);
  const next = await resolveNextEpisode({ ...replay!, audioLanguage: "sv", meta: series, baseUrl: DEFAULT_ADDON_URL }, new AbortController().signal);
  expect(lookup).toHaveBeenCalledWith("provider", "tt1234567:2:2", false, expect.any(AbortSignal));
  expect(next?.choices).toHaveLength(2);
  expect(next?.choices[1]?.stremio?.key).toBe("other");
  expect(next?.choices[0]).toMatchObject({ torrent: false, stremio: { key: "next", cached: true } });
});

it("keeps the automatic language, size and retry rules on a cloud episode change", async () => {
  const location = streamLocation("test", series, series.videos[0]!);
  const current = asStream(addon, "tt1234567:2:1", cached);
  const replay = await replaySelection(location, current.stremio!, "Test");
  vi.stubGlobal("fetch", vi.fn(async () => Response.json({ id: "test", name: "Test", version: "1", catalogs: [] })));
  vi.spyOn(backend, "stremioList").mockResolvedValue([addon]);
  vi.spyOn(backend, "streamReplay").mockResolvedValue(null);
  vi.spyOn(backend, "stremioStreams").mockResolvedValue([
    { ...cached, key: "peer", cached: false, hash: "a".repeat(40) },
    { ...cached, key: "wrong", filename: "Show.S02E03.mkv", audioLanguages: ["sv"] },
    { ...cached, key: "dub", filename: "Show.S02E02.mkv", audioLanguages: ["it"], subtitleLanguages: ["sv"] },
    { ...cached, key: "huge", filename: "Show.S02E02.mkv", audioLanguages: ["sv"], size: 9 * 2 ** 30 },
    { ...cached, key: "ok", filename: "Show.S02E02.mkv", audioLanguages: ["swe"] },
    { ...cached, key: "another", filename: "Show.S02E02.mkv", audioLanguages: ["sv"] },
  ]);
  const next = () => resolveNextEpisode({ ...replay!, automatic: true, audioLanguage: "sv", meta: series,
    baseUrl: DEFAULT_ADDON_URL }, new AbortController().signal);
  savePlayPreferences({ ...defaults, maxGiB: "2" });
  expect((await next())?.choices.map(c => c.stremio?.key)).toEqual(["ok", "another"]);
  savePlayPreferences({ ...defaults, maxGiB: "2", retry: false });
  expect((await next())?.choices).toMatchObject([{ automatic: true, torrent: false, stremio: { key: "ok" } }]);
});
