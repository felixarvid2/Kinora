import { airDay, episodeNumberKey, releaseDate, upcoming } from "./episodeDates";
import { episodeOrder, type SeriesVideo } from "./openStreams";
import { parseStreamTitle } from "./streamResume";
import { validImage } from "./resumeArtwork";
import type { ItemSummary, StreamTitle } from "@/types/api";

export type ShowSource = { kind: "stream"; location: string } |
  { kind: "library"; id: number; libraryId: number; server?: number };
export interface ShowInfo {
  source: ShowSource;
  title: string;
  year: number | null;
  poster: string | null;
}

export function libraryShow(item: Pick<ItemSummary, "id" | "libraryId" | "title" | "poster" | "year">, server?: number): ShowInfo {
  return {
    source: { kind: "library", id: item.id, libraryId: item.libraryId, server },
    title: item.title, poster: item.poster, year: item.year,
  };
}

export function streamShow(item: StreamTitle): ShowInfo {
  return { source: { kind: "stream", location: item.location }, title: item.title, year: item.year, poster: item.poster };
}

export interface CalendarEpisode {
  season: number;
  episode: number;
  title: string;
  released?: string;
  itemId?: number;
  watched?: boolean;
  availableAt?: number;
  unread?: boolean;
}

export interface FollowedShow extends ShowInfo {
  episodes: CalendarEpisode[];
  checkedAt: number;
  notify: boolean;
}

export function seriesKey(source: ShowSource) {
  return source.kind === "stream" ? source.location : [source.server ?? "local", source.libraryId, source.id].join("/");
}

const number = (n: unknown): n is number => typeof n === "number" && Number.isSafeInteger(n) && n >= 0;
const record = (v: unknown): v is Record<string, unknown> => !!v && typeof v === "object" && !Array.isArray(v);
const label = (value: string) => value.trim().slice(0, 256);

function readSource(raw: unknown): ShowSource | undefined {
  if (!record(raw)) return;
  if (raw.kind === "stream" && typeof raw.location === "string") {
    const key = parseStreamTitle(raw.location);
    // Calendar storage contains catalogue IDs, never playback URLs, API
    // keys, server addresses or a full provider response.
    if (key?.type === "series" && /^[\w.-]{1,160}$/.test(key.provider) && /^[\w.:-]{1,200}$/.test(key.itemId))
      return { kind: "stream", location: raw.location };
  }
  if (raw.kind === "library" && number(raw.id) && number(raw.libraryId)
    && (raw.server === undefined || number(raw.server))) {
    return { kind: "library", id: raw.id, libraryId: raw.libraryId, server: raw.server };
  }
}

function cover(source: ShowSource, raw: unknown): string | null {
  if (typeof raw !== "string" || raw.length > 1024) return null;
  if (source.kind === "stream") return validImage(raw) && !/[?#]/.test(raw) ? raw : null;
  return /^[\w.-][\w./-]*$/.test(raw) && !raw.includes("..") ? raw : null;
}

/** Validate again when reading local storage. A corrupt entry must not
 * break app start or send arbitrary identifiers to a provider. */
export function readShow(raw: unknown): FollowedShow | undefined {
  if (!record(raw) || !Array.isArray(raw.episodes) || typeof raw.title !== "string" || !raw.title.trim()) return;
  const source = readSource(raw.source);
  if (!source) return;
  const episodes: CalendarEpisode[] = [];
  const keys = new Set<string>();
  for (const ep of raw.episodes) {
    if (!record(ep) || !number(ep.season) || !number(ep.episode)) continue;
    const episode: CalendarEpisode = { season: ep.season, episode: ep.episode, title: typeof ep.title === "string" ? label(ep.title) : "" };
    const key = episodeNumberKey(episode);
    if (keys.has(key)) continue;
    keys.add(key);
    episode.released = releaseDate(ep.released);
    if (source.kind === "library" && number(ep.itemId)) episode.itemId = ep.itemId;
    if (number(ep.availableAt)) episode.availableAt = ep.availableAt;
    if (ep.watched === true) episode.watched = true;
    if (ep.unread === true && raw.notify === true && !episode.watched) episode.unread = true;
    episodes.push(episode);
  }
  return {
    source, title: label(raw.title), year: number(raw.year) ? raw.year : null, poster: cover(source, raw.poster),
    checkedAt: number(raw.checkedAt) ? raw.checkedAt : 0, notify: raw.notify === true,
    episodes: episodes.sort(episodeOrder),
  };
}

export function streamedEpisodes(videos: SeriesVideo[], watched: ReadonlySet<string>) {
  return videos.map(({ season, episode, title, released }): CalendarEpisode => ({
    season, episode, title, released, watched: watched.has(episodeNumberKey({ season, episode })),
  }));
}

/** The first snapshot is a baseline. An unreleased episode only becomes
 * available at its air date, even if it already had a catalogue entry. */
export function reconcileShow(info: ShowInfo, episodes: CalendarEpisode[], previous?: FollowedShow, now = new Date()) {
  const prior = new Map(previous?.episodes.map(e => [episodeNumberKey(e), e]));
  const show = readShow({ ...info, episodes, checkedAt: now.getTime(), notify: previous?.notify });
  if (!show || (previous && seriesKey(previous.source) !== seriesKey(show.source))) return;
  if (!show.episodes.length && previous?.episodes.length) return;
  let arrived = 0;
  for (const current of show.episodes) {
    const older = prior.get(episodeNumberKey(current));
    current.released ??= older?.released;
    current.availableAt = older?.availableAt;
    current.unread = !current.watched && show.notify && older?.unread || undefined;
    if (upcoming(current, now) || current.availableAt !== undefined) continue;
    current.availableAt = previous ? now.getTime() : current.released ? Date.parse(current.released) : 0;
    if (previous && !current.watched) {
      arrived++;
      if (show.notify) current.unread = true;
    }
  }
  return { show, arrived };
}

export function remaining(show: FollowedShow, now = new Date()) {
  return show.episodes.filter(e => !e.watched && !upcoming(e, now));
}

export function schedule(shows: FollowedShow[], month?: string) {
  return shows.flatMap(show => show.episodes.flatMap(episode => {
    const day = airDay(episode.released);
    return day && (!month || day.startsWith(month + "-")) ? [{ day, episode, show }] : [];
  })).sort((a, b) => a.day.localeCompare(b.day) || a.show.title.localeCompare(b.show.title) || episodeOrder(a.episode, b.episode));
}
