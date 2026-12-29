import { expect, it } from "vitest";
import { parseCatalogMetas } from "./openStreams";
import { browseSources, kidsByAudio, mergeTitles } from "./streamBrowse";
import type { AddonManifest } from "./openStreams";

const movie = { type: "movie", id: "movies-popular", name: "Movies" };
const series = { type: "series", id: "series-popular", name: "Series" };
const manifest: AddonManifest = {
  id: "org.kinora.open-streams", name: "Test", version: "1",
  types: ["movie", "series"], resources: ["catalog"], catalogs: [movie, series],
};

it("uses the provider's dedicated anime catalog or explicit genre, never general animation", () => {
  const dedicated = { ...movie, id: "anime-movies" };
  const filtered = { ...series, extra: [{ name: "genre", options: ["Animation", "Anime"] }] };
  const addon = { ...manifest, catalogs: [movie, dedicated, filtered] };
  expect(browseSources(addon, undefined, "anime", "popular")).toEqual([
    { catalog: dedicated }, { catalog: filtered, genre: "Anime" },
  ]);
  expect(browseSources(addon, undefined, "all", "popular")).toEqual([
    { catalog: movie }, { catalog: filtered },
    { catalog: dedicated, animeOnly: true }, { catalog: filtered, genre: "Anime", animeOnly: true },
  ]);
  expect(browseSources({ ...addon, catalogs: [dedicated] }, undefined, "all", "popular")).toEqual([{ catalog: dedicated }]);
  const animation = { ...movie, extra: [{ name: "genre", options: ["Animation"] }] };
  expect(browseSources({ ...manifest, catalogs: [animation] }, undefined, "anime", "popular")).toEqual([]);
  expect(browseSources(manifest, "another.plugin", "anime", "popular")).toEqual([]);
});

it("mixes both rankings, orders newest by year and keeps different types with the same ID", () => {
  const film = { ...movie, id: "shared", releaseInfo: "2020" };
  const show = { ...series, id: "shared", releaseInfo: "2025–" };
  const other = { ...movie, releaseInfo: "2024" };
  const pages = [[film, other], [show]];
  expect(mergeTitles(pages, "popular")).toEqual([film, show, other]);
  expect(mergeTitles(pages, "newest")).toEqual([show, other, film]);
  expect(mergeTitles([[film, other, other], [show]], "popular", [film])).toEqual([film, show, other]);
});

it("only mixes children's catalogs and explicit family genres in Kids", () => {
  const dedicated = { ...movie, id: "movies-kids" };
  const filtered = { ...series, extra: [{ name: "genre", options: ["Animation", "Family"] }] };
  expect(browseSources({ ...manifest, catalogs: [movie, dedicated, filtered] }, undefined, "kids", "popular"))
    .toEqual([{ catalog: dedicated }, { catalog: filtered, genre: "Family" }]);
  expect(browseSources({ ...manifest, catalogs: [
    { ...movie, extra: [{ name: "genre", options: ["Animation"] }] }, { ...series, id: "custom-kids" },
  ] }, undefined, "kids", "popular")).toEqual([]);
});

it("ranks spoken audio ahead of unknowns and mismatches, ignoring translations and subtitles", () => {
  const titles = parseCatalogMetas([
    { ...movie, id: "en", audioLanguages: ["eng"] },
    { ...movie, id: "unknown", language: "sv", subtitles: ["sv"], audioLanguage: "und" },
    { ...series, id: "both", spoken_languages: [{ iso_639_1: "sv" }, { iso_639_1: "en" }] },
    { ...series, id: "sv", spokenLanguages: "Svenska" },
  ], "movie");
  expect(kidsByAudio(titles, "sv").map(m => m.id)).toEqual(["both", "sv", "unknown", "en"]);
  expect(kidsByAudio(titles, "en").map(m => m.id)).toEqual(["en", "both", "unknown", "sv"]);
});
