import { resumeTitle, streamCard } from "./resumeArtwork";
import type { CatalogMeta, SeriesVideo } from "./openStreams";

type Episode = Pick<SeriesVideo, "season" | "episode">;
// An opaque source key can be excluded from a fresh lookup. Never put a
// signed link, account credential or full magnet in navigation state.
export interface CloudFailure {
  location: string;
  key?: string;
}

export interface StreamResume {
  cloudFailure?: CloudFailure;
  /** Exclude the last replay without copying a private URL to route state. */
  failedReplay?: boolean;
  provider?: string;
  itemId?: string;
  title: string;
  episode?: Episode;
  positionMs: number;
  previous?: string;
}

// The same film/episode can be served over HTTPS or by many different
// torrents. Only catalogue IDs belong in history and the playback queue.
export function streamLocation(provider: string, item: CatalogMeta, video: Episode | null) {
  const key = ["kinora-stream://v1", encodeURIComponent(provider), item.type, encodeURIComponent(item.id)].join("/");
  return video ? key + "/" + video.season + "/" + video.episode : key;
}

// A title link has no episode suffix, including for a whole series.
export function parseStreamTitle(location: string) {
  const match = /^kinora-stream:\/\/v1\/([^/]+)\/(movie|series)\/([^/]+)$/.exec(location);
  if (!match) return null;
  try {
    return { provider: decodeURIComponent(match[1]!), type: match[2]!, itemId: decodeURIComponent(match[3]!) };
  } catch {
    return null;
  }
}

export function parseStreamLocation(location: string) {
  const match = /^(.*)\/(\d+)\/(\d+)$/.exec(location);
  const title = parseStreamTitle(match?.[1] ?? location);
  if (!title || (title.type === "series") !== !!match) return null;
  return {
    provider: title.provider, itemId: title.itemId,
    episode: match ? { season: Number(match[2]), episode: Number(match[3]) } : undefined,
  };
}

export async function streamResume(location: string, positionMs: number, title?: string | null): Promise<StreamResume | null> {
  const key = parseStreamLocation(location);
  if (!key && !/^https?:\/\//i.test(location)) return null;
  const card = await streamCard(location);
  const oldTorrent = /^http:\/\/127\.0\.0\.1:\d+\/(?:t|torrent)\//i.test(location);
  if (!key && !card && !oldTorrent) return null;
  const name = card?.title || (key ? title || key.itemId : resumeTitle(location));
  // Older cards have no catalogue ID. Let the viewer confirm the matching
  // search result instead of assigning progress to the first hit.
  const episode = /(?:^|[ ._·-])s(\d{1,3})e(\d{1,4})(?=$|[ ._·-])/i.exec(name);
  if (key) return { ...key, positionMs, title: key.episode ? name.split(" · S")[0]! : name };
  return {
    title: name.slice(0, episode?.index).replace(/[ ·]+$/, "").replace(/\s*\((?:19|20)\d\d\)$/, "")
      .replace(/[ ._]+(?:\d{3,4}p|blu-?ray|web-?dl|hdtv|x26[45])\b.*/i, "").replace(/[._]+/g, " ").trim(),
    episode: episode ? { season: Number(episode[1]), episode: Number(episode[2]) } : undefined,
    positionMs, previous: location,
  };
}
