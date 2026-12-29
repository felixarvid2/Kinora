import type { PlaybackSnapshot, StreamActivity, StreamProgress, StreamTitle } from "@/types/api";
import { backend } from "./backend";
import { episodeOrder, type SeriesVideo } from "./openStreams";
import { streamCard } from "./resumeArtwork";
import { parseStreamLocation, parseStreamTitle } from "./streamResume";

export interface LibraryStream extends StreamTitle {
  automatic?: boolean;
  localId?: number;
  quick?: number;
  resume?: StreamProgress;
  episode?: { season: number; episode: number };
  watchedWithoutCatalogue?: string[];
  completed?: number;
  total?: number;
}

// The catalogue may contain several encodes of an episode. Only season and
// episode identify it, independently of the current torrent or playback URL.
export function rememberCatalogue(item: StreamTitle, videos: SeriesVideo[] = []) {
  const episodes = videos.filter((v) => v.id && Number.isInteger(v.season) && v.season >= 0
    && Number.isInteger(v.episode) && v.episode >= 0).sort(episodeOrder)
    .map((v): [number, number] => [v.season, v.episode]);
  return backend.rememberStreamCatalogue({ ...item, episodes });
}

export async function libraryStreams(
  saved: StreamTitle[], activity: StreamActivity, active: PlaybackSnapshot | null,
): Promise<LibraryStream[]> {
  const titles = new Map<string, LibraryStream>(saved.map((item) => [item.location, item]));
  const metadata = new Map(activity.catalogue.map((entry) => [entry.location, entry]));
  const groups = new Map<string, StreamActivity["playback"]>();
  let rows = activity.playback;
  if (active?.location && !active.idle && active.position >= 1 && parseStreamLocation(active.location)) {
    const location = active.location;
    rows = [{
      location, title: active.mediaTitle, positionMs: active.position * 1000,
      durationMs: active.duration ? active.duration * 1000 : null,
      watched: !!rows.find((row) => row.location === location)?.watched,
    }, ...rows.filter((row) => row.location !== location)];
  }
  for (const row of rows) {
    const key = parseStreamLocation(row.location);
    if (!key) continue;
    const location = key.episode ? row.location.replace(/\/\d+\/\d+$/, "") : row.location;
    const group = groups.get(location) ?? [];
    group.push(row);
    groups.set(location, group);
  }

  for (const key of titles.keys()) {
    if (!groups.has(key) && metadata.get(key)?.episodes.length) groups.set(key, []);
  }
  for (const [location, group] of groups) {
    const key = parseStreamTitle(location);
    if (!key) continue;
    const pinned = titles.get(location);
    const meta = metadata.get(location);
    const resume = group.find((row) => row.positionMs > 0);
    const watched = new Set(group.filter((row) => row.watched).map((row) => row.location));
    const episodes = new Set(meta?.episodes.map(([season, episode]) => ({ season, episode }))
      .sort(episodeOrder).map(({ season, episode }) => location + "/" + season + "/" + episode));
    const remaining = [...episodes].filter((id) => !watched.has(id));
    // Older series history has no episode list until the next detail visit.
    // Keep it available rather than guessing completion from one episode.
    if (!resume && !pinned && (key.type === "movie" || (episodes.size && !remaining.length))) continue;
    const latest = resume ?? group[0];
    const legacy = !meta && !pinned && latest ? await streamCard(latest.location) : null;
    const name = legacy?.title || latest?.title || key.itemId;
    const episode = parseStreamLocation(resume?.location ?? remaining[0] ?? "")?.episode;
    titles.set(location, {
      location, automatic: !pinned,
      title: pinned?.title ?? meta?.title ?? (key.type === "series" ? name.split(/ · S?\d*E\d+\b/)[0]! : name),
      poster: pinned?.poster ?? meta?.poster ?? legacy?.images.at(-1) ?? null,
      year: pinned?.year ?? meta?.year ?? null,
      resume, episode, total: episodes.size, completed: episodes.size - remaining.length,
      watchedWithoutCatalogue: !episodes.size && watched.size ? [...watched] : undefined,
    });
  }
  return [...titles.values()];
}

export function episodeKey(item: LibraryStream) {
  const episode = item.episode;
  return episode ? item.location + "/" + episode.season + "/" + episode.episode
    : parseStreamLocation(item.location) ? item.location : undefined;
}

// A title alone is ambiguous for remakes. Keep both cards if either year is
// missing or more than one provider/library entry could be the same work.
export function combineLibrary<T extends Pick<import("@/types/api").ItemSummary, "id" | "title" | "kind" | "year">>(
  local: T[], streams: LibraryStream[],
) {
  function identity(title: string, year: number | null, kind?: string) {
    return year && kind ? JSON.stringify([kind, title.normalize("NFC").trim().replace(/\s+/g, " ").toLowerCase(), year]) : "";
  }
  const matches = new Map<string, number>();
  for (const item of local) {
    const key = identity(item.title, item.year, item.kind === "show" ? "series" : item.kind === "movie" ? "movie" : undefined);
    if (key) matches.set(key, matches.has(key) ? -1 : item.id);
  }
  const keys = streams.map((s) => identity(s.title, s.year, parseStreamTitle(s.location)?.type));
  const seen = new Set<string>();
  for (const key of keys) {
    if (seen.has(key)) matches.delete(key);
    seen.add(key);
  }
  const merged = new Set<number>();
  const linked = streams.map((s,i) => {
    const localId = matches.get(keys[i]!);
    if (!localId || localId < 0) return s;
    merged.add(localId);
    return { ...s, localId };
  });
  return { linked, items: local.filter((i) => !merged.has(i.id)), merged };
}

// Only a click in this session may initiate playback. Reopening a history
// entry, refreshing the webview or returning from Player must not replay it.
let quickRequest: { location: string; id: number } | undefined;
let serial = 0;
export function quickPlay(item: LibraryStream) {
  quickRequest = { location: item.location, id: ++serial };
  return { ...item, quick: serial };
}
export function consumeQuickPlay(item?: LibraryStream) {
  if (!quickRequest || item?.quick !== quickRequest.id || item.location !== quickRequest.location) return false;
  quickRequest = undefined;
  return true;
}
