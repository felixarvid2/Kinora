// Sample catalogue for the in-browser mock backend. Titles are invented.

import type { ArtworkChoices, Candidate, ImageCandidate, PickableArt, HomeRows, ItemDetail, ItemKind, ItemQuery, ItemSummary, LibraryKind, SearchCount, SearchQuery, SearchResults } from "@/types/api";

let nextId = 1000;
export const items: ItemSummary[] = [];

const now = () => Math.floor(Date.now() / 1000);

function add(p: Partial<ItemSummary> & { kind: ItemKind; title: string; libraryId: number }): ItemSummary {
  const item: ItemSummary = {
    id: nextId++, year: null, parentId: null, parentTitle: null, seasonNumber: null, episodeNumber: null,
    episodeNumberEnd: null, trackNumber: null, discNumber: null, runtimeMs: null, rating: null, overview: null,
    poster: null, backdrop: null, addedAt: now() - items.length * 3600, watched: false, favorite: false, playCount: 0,
    positionMs: null, childCount: 0, unwatchedCount: 0, height: 1080, missing: false, ...p,
  };
  items.push(item);
  return item;
}

const MOVIES: [string, number, string][] = [
  ["Harbour Lights", 2019, "A lighthouse keeper's daughter uncovers the smuggling ring that runs her island."],
  ["The Long Thaw", 2022, "When the glacier retreats, a research team finds something that should not exist."],
  ["Paper Satellites", 2016, "Two teenagers build a radio telescope from scrap and hear a reply."],
  ["Nine Bridges", 2008, "A courier has one night to cross a city that wants her stopped."],
  ["Salt and Ember", 2021, "A chef returns to the coastal village she fled, and to the restaurant she burned."],
  ["Quiet Orbit", 2013, "Alone on a station, an engineer starts receiving letters from Earth dated next year."],
  ["The Cartographer", 1998, "A mapmaker is hired to chart a valley that appears on no older map."],
  ["Low Tide Blues", 2005, "A jazz trio's farewell tour goes wrong in every small town on the coast."],
];

export function populate(libraryId: number, kind: LibraryKind) {
  if (kind === "movies" || kind === "home_videos" || kind === "other") {
    MOVIES.forEach(([title, year, overview], i) =>
      add({ libraryId, kind: "movie", title, year, overview, runtimeMs: (95 + i * 7) * 60_000, rating: 6 + (i % 4) * 0.7, height: i % 3 === 0 ? 2160 : 1080, watched: i === 3, playCount: i === 3 ? 1 : 0, positionMs: i === 1 ? 41 * 60_000 : null }),
    );
  } else if (kind === "tv" || kind === "anime") {
    for (const [name, seasons] of [["Northern Lights", 2], ["The Archive", 1], ["Kitchen Table", 3]] as const) {
      const show = add({ libraryId, kind: "show", title: name, year: 2018, overview: `${name}: a series about people who keep going.` });
      for (let s = 1; s <= seasons; s++) {
        const season = add({ libraryId, kind: "season", title: `Season ${s}`, parentId: show.id, parentTitle: name, seasonNumber: s });
        for (let e = 1; e <= 6; e++) {
          add({ libraryId, kind: "episode", title: `Episode ${e}`, parentId: season.id, parentTitle: name, seasonNumber: s, episodeNumber: e, runtimeMs: 44 * 60_000, watched: name === "Northern Lights" && s === 1 && e <= 2 });
        }
      }
    }
  } else {
    for (const [artist, album, year] of [["Vast Coast", "Tidal Hymns", 2020], ["Mira Lund", "Night Trains", 2017]] as const) {
      const a = add({ libraryId, kind: "artist", title: artist });
      const al = add({ libraryId, kind: "album", title: album, year, parentId: a.id, parentTitle: artist, height: null });
      ["Opening", "Northbound", "Glass", "Lanterns", "Home Again"].forEach((t, i) =>
        add({ libraryId, kind: "track", title: t, parentId: al.id, parentTitle: artist, trackNumber: i + 1, runtimeMs: 200_000 + i * 15_000, height: null }),
      );
    }
  }
  recount();
}

function descendants(id: number): ItemSummary[] {
  const kids = items.filter((i) => i.parentId === id);
  return kids.concat(kids.flatMap((k) => descendants(k.id)));
}

function recount() {
  for (const i of items) {
    i.childCount = items.filter((c) => c.parentId === i.id).length;
    i.unwatchedCount = descendants(i.id).filter((d) => (d.kind === "episode" || d.kind === "track") && !d.watched).length;
  }
}

export function removeLibrary(libraryId: number) {
  for (let i = items.length - 1; i >= 0; i--) if (items[i]!.libraryId === libraryId) items.splice(i, 1);
}

export function listItems(q: ItemQuery): ItemSummary[] {
  const all = matching(q);
  let start = q.offset ?? 0;
  if (q.afterId !== undefined) {
    // The page continues after that item, as the database does; an item
    // that is gone leaves no page rather than repeating the ones before.
    const at = all.findIndex((i) => i.id === q.afterId);
    if (at < 0) return [];
    start = at + 1;
  }
  return all.slice(start, start + (q.limit ?? 500));
}

export function countItems(q: ItemQuery): number {
  return matching(q).length;
}

/** Kinds global search looks in, in the database's order. */
const SEARCH_KINDS: ItemKind[] = ["movie", "video", "show", "episode", "artist", "album", "track"];

const MAX_PER_KIND = 200;
const MAX_OFFSET = 100_000;

/**
 * A page per kind, with how many items of each kind match in all. The
 * page is bounded like the database's, so a hostile caller gains nothing.
 */
export function search(q: SearchQuery): SearchResults {
  const words = q.text.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(Boolean);
  if (!words.length) return { items: [], counts: [] };
  const hit = (t: string | null) => !!t && words.every((w) => t.toLowerCase().split(/[^\p{L}\p{N}]+/u).some((x) => x.startsWith(w)));
  const kinds = q.kinds?.length ? SEARCH_KINDS.filter((k) => q.kinds!.includes(k)) : SEARCH_KINDS;
  const limit = Math.min(MAX_PER_KIND, Math.max(1, Math.floor(q.limit ?? 24)));
  const offset = Math.min(MAX_OFFSET, Math.max(0, Math.floor(q.offset ?? 0)));
  const page: ItemSummary[] = [];
  const counts: SearchCount[] = [];
  for (const kind of kinds) {
    const matches = itemsOf(kind).filter((i) => hit(i.title) || hit(i.overview));
    // A title match ranks above one that only matches the description.
    const ranked = [...matches.filter((i) => hit(i.title)), ...matches.filter((i) => !hit(i.title))];
    if (matches.length) counts.push({ kind, total: matches.length });
    page.push(...ranked.slice(offset, offset + limit));
  }
  return { items: page, counts };
}

function itemsOf(kind: ItemKind): ItemSummary[] {
  return items.filter((i) => i.kind === kind);
}

function matching(q: ItemQuery): ItemSummary[] {
  let out = items.filter(
    (i) =>
      (q.libraryId === undefined || i.libraryId === q.libraryId) &&
      (!q.libraryIds?.length || q.libraryIds.includes(i.libraryId)) &&
      (!q.kinds?.length || q.kinds.includes(i.kind)) &&
      (q.parentId === undefined || i.parentId === q.parentId) &&
      (!q.unwatchedOnly || !i.watched) &&
      (!q.favoritesOnly || i.favorite) &&
      (q.minHeight === undefined || (i.height ?? 0) >= q.minHeight) &&
      (q.minYear === undefined || (i.year ?? 0) >= q.minYear) &&
      (q.maxYear === undefined || (i.year ?? 9999) <= q.maxYear) &&
      (!q.ids?.length || q.ids.includes(i.id)) &&
      (!q.genre || (i.kind === "movie" && ["Drama", "Mystery"].includes(q.genre))) &&
      (q.personId === undefined || (i.kind === "movie" && mockCredits(i.id).some((c) => c.personId === q.personId))) &&
      (!q.search || i.title.toLowerCase().includes(q.search.toLowerCase())),
  );
  const key = (i: ItemSummary): string | number =>
    q.sort === "added" ? i.addedAt : q.sort === "year" ? (i.year ?? 0) : q.sort === "rating" ? (i.rating ?? 0)
      : q.sort === "number" ? (i.seasonNumber ?? 0) * 1000 + (i.episodeNumber ?? i.trackNumber ?? 0)
      : i.title.replace(/^the /i, "").toLowerCase();
  out = [...out].sort((a, b) => (key(a) < key(b) ? -1 : key(a) > key(b) ? 1 : 0));
  if (q.descending) out.reverse();
  return out;
}

export function detail(id: number): ItemDetail {
  const i = items.find((x) => x.id === id);
  if (!i) throw { kind: "not_found", message: `item ${id} was not found` };
  const ancestors = [];
  for (let p = items.find((x) => x.id === i.parentId); p; p = items.find((x) => x.id === p!.parentId)) ancestors.unshift({ id: p.id, kind: p.kind, title: p.title });
  const playable = ["movie", "episode", "track", "video"].includes(i.kind);
  return {
    ...i, originalTitle: null, tagline: null, releaseDate: null, contentRating: null, matchStatus: matched.has(i.id) ? "manual" : "unmatched",
    lockedFields: [], genres: i.kind === "movie" ? ["Drama", "Mystery"] : [], credits: i.kind === "movie" ? mockCredits(i.id) : [], externalIds: matched.has(i.id) ? [{ provider: matched.get(i.id)!.provider, externalId: matched.get(i.id)!.id }] : [], ancestors,
    files: playable ? [{
      id: i.id, path: `/media/${i.parentTitle ?? i.title}/${i.title}.mkv`, sizeBytes: 4_200_000_000, container: "matroska",
      durationMs: i.runtimeMs, bitrate: 8_000_000, width: i.height ? Math.round((i.height * 16) / 9) : null, height: i.height, missing: false, preferred: false,
      streams: [
        { streamIndex: 0, kind: "video", codec: "hevc", profile: "Main 10", language: null, title: null, width: 1920, height: i.height, frameRate: 23.976, hdr: i.height === 2160 ? "HDR10" : null, channels: null, channelLayout: null, sampleRate: null, bitDepth: 10, isDefault: true, isForced: false },
        { streamIndex: 1, kind: "audio", codec: "eac3", profile: null, language: "eng", title: null, width: null, height: null, frameRate: null, hdr: null, channels: 6, channelLayout: "5.1", sampleRate: 48000, bitDepth: null, isDefault: true, isForced: false },
        { streamIndex: 2, kind: "subtitle", codec: "subrip", profile: null, language: "swe", title: null, width: null, height: null, frameRate: null, hdr: null, channels: null, channelLayout: null, sampleRate: null, bitDepth: null, isDefault: false, isForced: false },
      ],
      subtitles: [],
    }] : [],
  };
}

export function setWatched(id: number, watched: boolean) {
  for (const i of [items.find((x) => x.id === id), ...descendants(id)]) if (i) { i.watched = watched; if (watched) i.positionMs = null; }
  recount();
}

export function setFavorite(id: number, favorite: boolean) {
  const i = items.find((x) => x.id === id);
  if (i) i.favorite = favorite;
}

export function edit(id: number, e: { title?: string; year?: number; overview?: string }) {
  const i = items.find((x) => x.id === id);
  if (!i) return;
  if (e.title !== undefined) i.title = e.title;
  if (e.year !== undefined) i.year = e.year;
  if (e.overview !== undefined) i.overview = e.overview;
}

const matched = new Map<number, { provider: string; id: string }>();

/** Fake search results, so the fix-match dialog can be exercised in a browser. */
export function searchCandidates(id: number, query?: string): Candidate[] {
  const i = items.find((x) => x.id === id);
  if (!i) throw { kind: "not_found", message: `item ${id} was not found` };
  const title = query?.trim() || i.title;
  const kind = (i.kind === "show" ? "show" : i.kind === "album" ? "album" : i.kind === "artist" ? "artist" : "movie") as Candidate["kind"];
  const provider = kind === "album" || kind === "artist" ? "musicbrainz" : kind === "show" ? "tvmaze" : "tmdb";
  return [0, 1, 2].map((n) => ({
    provider,
    id: `${provider}-${id}-${n}`,
    kind,
    title: n === 0 ? title : `${title} ${["", "(Remake)", "Returns"][n]}`,
    year: i.year ? i.year + n * 7 : null,
    overview: n === 0 ? "The closest match for this title." : null,
    imageUrl: null,
    subtitle: kind === "album" ? i.parentTitle : null,
    providerScore: 1 - n / 3,
  }));
}

export function applyMatch(id: number, provider: string, providerId: string) {
  const i = items.find((x) => x.id === id);
  if (!i) return;
  matched.set(id, { provider, id: providerId });
}

export function homeRows(): HomeRows {
  const by = (kinds: ItemKind[]) => listItems({ kinds, sort: "added", descending: true, limit: 20 });
  return {
    continueWatching: items.filter((i) => i.positionMs),
    nextUp: items.filter((i) => i.kind === "episode" && !i.watched && i.parentTitle === "Northern Lights").slice(0, 1),
    recentlyAddedMovies: by(["movie"]),
    recentlyAddedShows: by(["show"]),
    recentlyAdded: by(["movie", "episode", "album"]),
    recentlyWatched: items.filter((i) => i.playCount > 0),
    favorites: items.filter((i) => i.favorite),
  };
}

export function reset() {
  items.length = 0;
  matched.clear();
  nextId = 1000;
}

// Invented people: every movie has the same director and two of three actors.
const PEOPLE = ["Ingrid Varga", "Tomas Ekwall", "Mireille Okafor", "Jun Sato"];
function mockCredits(itemId: number) {
  const actors = [1, 2, 3].filter((n) => (itemId + n) % 3 !== 0);
  return [
    { personId: 100, name: PEOPLE[0]!, role: "director", character: null, photoPath: null },
    ...actors.map((n) => ({ personId: 100 + n, name: PEOPLE[n]!, role: "actor", character: `Role ${n}`, photoPath: null })),
  ];
}

export function person(id: number) {
  const index = id - 100;
  if (!PEOPLE[index]) throw { kind: "not_found", message: `person ${id} was not found` };
  const credits = items
    .filter((i) => i.kind === "movie")
    .flatMap((i) => mockCredits(i.id).filter((c) => c.personId === id).map((c) => ({ item: i, role: c.role, character: c.character })))
    .sort((a, b) => (b.item.year ?? 0) - (a.item.year ?? 0));
  return { id, name: PEOPLE[index]!, photoPath: null, provider: null, externalId: null, credits };
}

// Artwork picker: generated images stand in for provider artwork.
const chosenArt = new Map<string, { source: string; remoteUrl: string | null }>();

function svgImage(w: number, h: number, hue: number, label: string): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="hsl(${hue} 60% 45%)"/><stop offset="1" stop-color="hsl(${(hue + 50) % 360} 40% 15%)"/></linearGradient></defs><rect width="100%" height="100%" fill="url(#g)"/><text x="50%" y="88%" fill="white" font-family="sans-serif" font-size="${Math.round(w / 9)}" text-anchor="middle">${label}</text></svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
}

export function artworkChoices(id: number): ArtworkChoices {
  const i = items.find((x) => x.id === id);
  if (!i) throw new Error(`item ${id} not found`);
  const posterKind: PickableArt = i.kind === "album" ? "cover" : "poster";
  const candidates: ImageCandidate[] = [];
  if (matched.has(id)) {
    for (let n = 0; n < 4; n++) {
      const url = svgImage(400, i.kind === "album" ? 400 : 600, (n * 70 + 20) % 360, `${n + 1}`);
      candidates.push({ provider: "tmdb", kind: posterKind, url, preview: url, width: 1000, height: 1500, language: n === 1 ? "en" : null });
    }
    if (i.kind === "movie" || i.kind === "show") {
      for (let n = 0; n < 2; n++) {
        const url = svgImage(640, 360, (n * 120 + 200) % 360, `${n + 1}`);
        candidates.push({ provider: "tmdb", kind: "backdrop", url, preview: url, width: 3840, height: 2160, language: null });
      }
    }
  }
  const selected: ArtworkChoices["selected"] = [];
  for (const kind of ["poster", "backdrop", "cover"] as PickableArt[]) {
    const c = chosenArt.get(`${id}:${kind}`);
    if (c) selected.push({ kind, ...c });
  }
  return { candidates, selected };
}

export function chooseArtwork(id: number, kind: PickableArt, url: string | null, source = "user") {
  const i = items.find((x) => x.id === id);
  if (!i) return;
  if (url === null) chosenArt.delete(`${id}:${kind}`);
  else chosenArt.set(`${id}:${kind}`, { source, remoteUrl: url });
  if (kind === "backdrop") i.backdrop = url;
  else i.poster = url;
}
