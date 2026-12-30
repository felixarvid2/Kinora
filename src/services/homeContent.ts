import type { HomeRows, ItemSummary, PlaybackPosition, RemoteServer } from "@/types/api";
import { backend } from "./backend";
import { parseCatalogMetas } from "./openStreams";
import { parseStreamTitle, streamLocation } from "./streamResume";
import { episodeKey, type LibraryStream } from "./streamLibrary";
import { loadStreamPlugin } from "./streamPlugin";
import { isPlayable } from "@/lib/items";

export type HomeCard =
  | { kind: "media"; item: ItemSummary; server?: RemoteServer }
  | { kind: "stream"; stream: LibraryStream; overview?: string; backdrop?: string }
  | { kind: "history"; position: PlaybackPosition; stream?: LibraryStream; title?: string | null };

export const mediaCards = (items: ItemSummary[], server?: RemoteServer): HomeCard[] =>
  items.map(item => ({ kind: "media", item, server }));

export function cardId(card: HomeCard) {
  if (card.kind === "media") return (card.server ? "remote/" + card.server.id : "local") + "/" + card.item.id;
  return card.kind === "history" ? card.position.location : episodeKey(card.stream) ?? card.stream.location;
}

function identity(card: HomeCard) {
  // A title alone is a poor match for remakes. Keep unrelated editions
  // separate when the year or series identity is unknown.
  const key = (kind: string, title: string, year?: number | null, season?: number | null, episode?: number | null) =>
    year && title.trim() ? JSON.stringify([kind, title.normalize("NFC").trim().replace(/\s+/g, " ").toLowerCase(), year, season, episode]) : null;
  if (card.kind === "media") {
    const item = card.item;
    if (item.kind === "episode" && item.parentTitle && item.episodeNumber != null)
      return key("episode", item.parentTitle, item.year, item.seasonNumber, item.episodeNumber);
    if (item.kind === "movie" || item.kind === "show") return key(item.kind, item.title, item.year);
  } else if (card.stream) {
    const { episode, title, year, location } = card.stream;
    if (episode) return key("episode", title, year, episode.season, episode.episode);
    return key(parseStreamTitle(location)?.type === "series" ? "show" : "movie", title, year);
  }
  return null;
}

function source(card: HomeCard) {
  return card.kind === "media" ? (card.server ? "remote/" + card.server.id : "local") : "stream";
}

/** Combine sources within a shelf. Only collapse unambiguous cross-library
 * matches. Two files from one library can be deliberate different edits. */
export function combineCards(...groups: HomeCard[][]): HomeCard[] {
  const unique = new Map<string, HomeCard>();
  const bySource = new Map<string, Set<string>>();
  const ambiguous = new Set<string>();
  for (const card of groups.flat()) {
    const id = cardId(card);
    if (unique.has(id)) continue;
    unique.set(id, card);
    const key = identity(card);
    if (!key) continue;
    const sources = bySource.get(key) ?? new Set<string>();
    if (sources.has(source(card))) ambiguous.add(key);
    sources.add(source(card));
    bySource.set(key, sources);
  }
  const result = new Map<string, HomeCard>();
  for (const [id, card] of unique) {
    const key = identity(card);
    const target = key && !ambiguous.has(key) ? key : id;
    const old = result.get(target);
    if (!old || (old.kind === "media" && old.item.missing)) result.set(target, card);
  }
  return [...result.values()];
}

export function linkForMedia(item: ItemSummary, server?: RemoteServer) {
  if (!server) return "/item/" + item.id;
  const query = new URLSearchParams({ library: String(item.libraryId) });
  if (isPlayable(item.kind)) query.set("item", String(item.id));
  else query.set("trail", JSON.stringify([[item.id + ":" + item.kind, item.title]]));
  return "/remote/" + server.id + "?" + query;
}

export function resumableStreams(positions: PlaybackPosition[], library: LibraryStream[], titles: Map<string, string | null>) {
  const byLocation = new Map(library.map(s => [episodeKey(s), s]));
  return positions.filter(p => p.fileId == null).map((position): HomeCard => ({
    kind: "history", position, stream: byLocation.get(position.location), title: titles.get(position.location),
  }));
}

// Make a small taste profile from the local database. No watch history or
// searches are sent to the server or to a catalog provider.
export async function recommendations(rows: HomeRows): Promise<ItemSummary[]> {
  const seeds = [...new Set([...rows.favorites, ...rows.recentlyWatched]
    .filter(item => ["movie", "show", "episode"].includes(item.kind)).map(item => item.id))].slice(0, 6);
  if (!seeds.length) return [];
  const details = await Promise.all(seeds.map(id => backend.itemDetail(id).catch(() => null)));
  const genres = new Map<string, number>();
  for (const entry of details) for (const genre of entry?.genres ?? []) {
    if (genre.trim()) genres.set(genre, (genres.get(genre) ?? 0) + 1);
  }
  const preferred = [...genres].sort((a, b) => b[1] - a[1]).slice(0, 3);
  const recent = new Set([...rows.continueWatching, ...rows.recentlyWatched, ...rows.favorites].map(i => i.id));
  const interests = new Set<ItemSummary["kind"]>(details.flatMap(d => d ? [d.kind === "episode" ? "show" : d.kind] : []));
  const batches = await Promise.all((preferred.length ? preferred : [[undefined, 1] as const]).map(([genre]) =>
    backend.listItems({ kinds: ["movie", "show"], genre, unwatchedOnly: true, sort: "rating", descending: true, limit: 32 }).catch(() => [])));
  const candidates = new Map<number, { item: ItemSummary; score: number }>();
  batches.forEach((items, i) => {
    for (const item of items) {
      if (item.missing || item.watched || item.positionMs || recent.has(item.id)) continue;
      const previous = candidates.get(item.id)?.score ?? Number(interests.has(item.kind));
      candidates.set(item.id, { item, score: previous + (preferred[i]?.[1] ?? 1) });
    }
  });
  return [...candidates.values()].sort((a, b) => b.score - a.score || (b.item.rating ?? 0) - (a.item.rating ?? 0))
    .slice(0, 16).map(entry => entry.item);
}

/** Only use the enabled built-in catalog. Never query private sources,
 * installed Stremio manifests or playback links when opening Home. */
export async function trendingCards(): Promise<HomeCard[]> {
  const id = "org.kinora.open-streams";
  const plugin = await loadStreamPlugin(id);
  if (!plugin || plugin.info.id !== id) return [];
  const pages = await Promise.all((["movie", "series"] as const).map(async type => {
    const name = type === "movie" ? "movies-popular" : "series-popular";
    const raw = await plugin.api.catalog(type, name, "", 0);
    if (!raw || typeof raw !== "object" || !("metas" in raw) || !Array.isArray(raw.metas)) return [];
    return parseCatalogMetas(raw.metas, type).filter(m => m.type === type).slice(0, 10).map((item): HomeCard => ({
      kind: "stream", stream: {
        location: streamLocation(id, item, null), title: item.name, poster: item.poster ?? null,
        year: Number(item.releaseInfo?.match(/\b\d{4}\b/)?.[0]) || null,
      },
      overview: item.description, backdrop: item.background,
    }));
  }).map(request => request.catch(() => [])));
  return Array.from({ length: 10 }, (_, index) => pages.flatMap(page => page[index] ?? [])).flat();
}
