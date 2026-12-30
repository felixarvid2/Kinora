import { titleWords } from "./localSuggestions";
import type { HomeRows, ItemDetail, ItemQuery, ItemSummary, PlaybackPosition, RemoteServer } from "@/types/api";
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
  // Alternate favourites and viewing history. One long series cannot
  // displace every other show or film from this profile's sample.
  const seen = new Set<string>();
  const seeds:ItemSummary[]=[];
  const plays = [...rows.recentlyWatched,...rows.continueWatching];
  for (let i=0; i<Math.max(plays.length,rows.favorites.length) && seeds.length<8; i++) {
    for (const item of [plays[i],rows.favorites[i]]) {
      if (!item || !["movie","show","episode"].includes(item.kind)) continue;
      const key = item.kind==="episode" && item.parentTitle ? "show/"+item.parentTitle : "id/"+item.id;
      if (!seen.has(key)) { seen.add(key); seeds.push(item); }
    }
  }
  if (!seeds.length) return [];
  const more = new Map<number,Promise<ItemDetail|null>>();
  const detail = (id:number) => {
    if (!more.has(id)) more.set(id,backend.itemDetail(id).catch(()=>null));
    return more.get(id)!;
  };
  const details = await Promise.all(seeds.map(async seed=>{
    const d = await detail(seed.id);
    const show = d?.kind==="episode" && d.ancestors.find(a=>a.kind==="show");
    return show ? await detail(show.id) ?? d : d;
  }));
  const genres = new Map<string, number>();
  const people = new Map<number, number>();
  const recent = new Set([...rows.continueWatching, ...rows.recentlyWatched, ...rows.favorites].map(i => i.id));
  const interests = new Set<string>();
  const included = new Set<number>();
  const words = new Set<string>();
  const years:number[]=[];
  for(const entry of details) {
    if (!entry || included.has(entry.id)) continue;
    recent.add(entry.id);
    included.add(entry.id);
    interests.add(entry.kind==="episode"?"show":entry.kind);
    const weight = entry.favorite?3:entry.watched?2:1;
    if(entry.year) years.push(entry.year);
    for(const word of titleWords(entry.title)) words.add(word);
    for(const genre of entry.genres) {
      if (genre.trim()) genres.set(genre,(genres.get(genre)??0)+weight);
    }
    for(const credit of entry.credits.slice(0,12)) {
      const multiplier = ["creator","director"].includes(credit.role)?2:credit.role==="actor"?1:0;
      if (multiplier) people.set(credit.personId,(people.get(credit.personId)??0)+weight*multiplier);
    }
  }
  const filters:{query:ItemQuery; weight:number}[] = [
    ...[...genres].sort((a,b)=>b[1]-a[1]).slice(0,3).map(([genre,weight])=>({query:{genre},weight})),
    ...[...people].sort((a,b)=>b[1]-a[1]).slice(0,2).map(([personId,weight])=>({query:{personId},weight})),
  ];
  if (!filters.length) filters.push({query:{},weight:1});
  const batches = await Promise.all(filters.map(({query})=>
    backend.listItems({kinds:["movie","show"],...query,unwatchedOnly:true,sort:"rating",descending:true,limit:32}).catch(()=>[])));
  const candidates = new Map<number, { item: ItemSummary; score: number }>();
  batches.forEach((items,i)=>{
    for(const item of items) {
      if (item.missing || item.favorite || item.playCount>0 || item.watched || item.positionMs || recent.has(item.id)) continue;
      const known=candidates.get(item.id);
      if (known) { known.score+=filters[i]!.weight; continue; }
      const series=[...titleWords(item.title)].some(word=>words.has(word));
      const era=!!item.year && years.some(year=>Math.abs(year-item.year!)<=5);
      const score=filters[i]!.weight + Number(interests.has(item.kind)) + Number(era) + Number(series)*4;
      candidates.set(item.id,{item,score});
    }
  });
  return [...candidates.values()].sort((a,b)=>b.score-a.score || (b.item.rating??0)-(a.item.rating??0) || a.item.id-b.item.id)
    .slice(0,16).map(entry=>entry.item);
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
