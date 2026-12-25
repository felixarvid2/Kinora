import type { PlaybackSnapshot, StreamActivity, StreamProgress, StreamTitle } from "@/types/api";
import { backend } from "./backend";
import { episodeOrder, type SeriesVideo } from "./openStreams";
import { streamCard } from "./resumeArtwork";
import { parseStreamLocation, parseStreamTitle } from "./streamResume";

export interface LibraryStream extends StreamTitle {
  automatic?: boolean;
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

  for (const [location, group] of groups) {
    const key = parseStreamTitle(location)!;
    const pinned = titles.get(location);
    const meta = metadata.get(location);
    const resume = group.find((row) => row.positionMs > 0);
    const watched = new Set(group.filter((row) => row.watched).map((row) => row.location));
    const episodes = new Set(meta?.episodes.map(([s, e]) => location + "/" + s + "/" + e));
    const remaining = [...episodes].filter((id) => !watched.has(id));
    // Older series history has no episode list until the next detail visit.
    // Keep it available rather than guessing completion from one episode.
    if (!resume && !pinned && (key.type === "movie" || (episodes.size && !remaining.length))) continue;
    const latest = resume ?? group[0]!;
    const legacy = !meta && !pinned ? await streamCard(latest.location) : null;
    const name = legacy?.title || latest.title || key.itemId;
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
