import type { SubtitleQuery } from "@/types/api";
import type { StreamPluginApi } from "./streamPlugin";

interface PlayingStream {
  location: string;
  filename: string;
  size?: number;
  title: string;
  year?: number;
  imdbId?: string;
  season?: number;
  episode?: number;
}

let playing: PlayingStream | undefined;

export function rememberStream(stream: PlayingStream) {
  playing = stream;
}

function basename(name: string) {
  return name.split(/[?#]/)[0]?.split(/[\\/]/).pop()?.trim().slice(0, 300) || null;
}

export function subtitleTitle(title: string, fileName?: string | null) {
  const text = title.trim();
  // A raw stream URL can contain a debrid token and a private path.
  if (/(?:[a-z]+:\/\/|magnet:\?|[?&](?:token|key|auth)=)/i.test(text)) return fileName ?? "";
  return text.replace(/^.*[\\/]/, "").slice(0, 300);
}

export function subtitleContext(query: SubtitleQuery, location?: string) {
  if (!playing || playing.location !== location) {
    let name = query.fileName ?? "";
    if (location && /^https?:/i.test(location)) {
      try { name = decodeURIComponent(name); } catch { /* malformed URL escape */ }
      name = basename(name) ?? "";
      if (!/\.[a-z0-9]{2,5}$/i.test(name)) name = "";
    }
    const fileName = basename(name);
    return { ...query, title: subtitleTitle(query.title, fileName), fileName };
  }
  return {
    ...query, title: subtitleTitle(playing.title, basename(playing.filename)), year: playing.year ?? null,
    season: playing.season ?? null, episode: playing.episode ?? null,
    fileName: basename(playing.filename), imdbId: playing.imdbId, videoSize: playing.size,
  };
}

export async function streamSuggestions(
  search: NonNullable<StreamPluginApi["subtitles"]>,
  q: SubtitleQuery & { imdbId?: string; videoSize?: number },
) {
  const common = {
    title: q.title, year: q.year ?? undefined, imdbId: q.imdbId,
    ...(q.season != null && q.episode != null
      ? { type: "series" as const, season: q.season, episode: q.episode }
      : { type: "movie" as const }),
  };
  if (q.fileName) {
    try {
      const result = await search({ ...common, filename: basename(q.fileName) ?? undefined, videoSize: q.videoSize });
      const tracks = (result as { subtitles?: unknown } | null)?.subtitles;
      if (Array.isArray(tracks) && tracks.length) return result;
    } catch { /* Some providers only accept a title or IMDb ID. */ }
  }
  return search(common);
}

function releaseKey(name: string) {
  return name.toLowerCase().replace(/\.(mkv|avi|mp4|mov|webm|m4v|ts|srt|vtt|ass|ssa)$/i, "")
    .replace(/[^\p{L}\p{N}]+/gu, " ").trim();
}

export function matchesRelease(filename: string | null, label: string) {
  if (!filename) return false;
  const key = releaseKey(filename);
  return !!key && releaseKey(label.split(" · ").at(-1) ?? "") === key;
}
