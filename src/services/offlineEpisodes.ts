import { profileKey } from "@/lib/profile";
import { backend } from "./backend";
import { canDownload, permanentSource } from "./savedStreams";
import { languageRank } from "./sourceOrder";
import { episodeLanguage, resolveNextEpisode, type EpisodeContext } from "./streamEpisodes";
import { preferences, type TrackPreferences } from "./seriesTracks";
import { parseStreamLocation } from "./streamResume";

const cleanupKey = profileKey("kinora.cleanup.episodes");
const trackKey = (id: number) => profileKey("kinora.offline.tracks." + id);

export function cleanupEnabled() {
  try { return localStorage.getItem(cleanupKey) === "on"; } catch { return false; }
}

export function setCleanup(enabled: boolean) {
  localStorage.setItem(cleanupKey, enabled ? "on" : "off");
}

export function downloadTracks(from: string, active?: TrackPreferences): TrackPreferences {
  const { audio, specific, subtitle, audioDelay, subtitleDelay } = preferences(from);
  return {
    audio: active?.audio ?? (specific === undefined ? audio : specific),
    subtitle: active?.subtitle === undefined ? subtitle : active.subtitle,
    audioDelay: active?.audioDelay ?? audioDelay,
    subtitleDelay: active?.subtitleDelay ?? subtitleDelay,
  };
}

export function saveOfflineTracks(id: number, location: string, tracks = downloadTracks(location)) {
  try { localStorage.setItem(trackKey(id), JSON.stringify({ location, tracks })); } catch { /* Series defaults still apply. */ }
}

export function offlineTracks(id: number, location: string) {
  try {
    const saved = JSON.parse(localStorage.getItem(trackKey(id)) ?? "null");
    if (saved?.location === location) return saved.tracks as TrackPreferences;
  } catch { /* Ignore damaged preferences. */ }
}

export async function removeCopy(id: number) {
  await backend.removeDownload(id);
  try { localStorage.removeItem(trackKey(id)); } catch { /* No file remains. */ }
}

// Only clean up a finished offline episode after its player has closed.
// An online rewatch or manually ticking a whole season never deletes copies.
export async function cleanupFinished(id: number, location: string) {
  if (!cleanupEnabled() || !parseStreamLocation(location)?.episode) return;
  const copy = (await backend.downloads()).find((d) => d.id === id && d.streamLocation === location);
  if (!copy?.travel || copy.status !== "done" || !cleanupEnabled()) return;
  await removeCopy(id);
}

export async function queueFollowing(current: EpisodeContext, signal: AbortSignal, count = 3, tracks = downloadTracks(current.location)) {
  if (!parseStreamLocation(current.location)?.episode || current.viaDebrid || current.stremio) return 0;
  const series = current.location.replace(/\/\d+\/\d+$/, "");
  const [copies, progress] = await Promise.all([backend.downloads(), backend.streamProgress(series)]);
  const skip = new Set([...copies.map((d) => d.streamLocation), ...progress.filter((p) => p.watched).map((p) => p.location)]);
  let added = 0;
  const context = { ...current, audioLanguage: tracks.audio?.language || episodeLanguage(current) };
  let cursor = context;
  // Limit provider traffic even in a long series. Never change transport or
  // persist signed URLs, and do not silently substitute another language.
  for (let i = 0; i < 12 && added < Math.min(3, count); i++) {
    signal.throwIfAborted();
    const next = await resolveNextEpisode(cursor, signal);
    if (!next || !next.location.startsWith(series + "/")) break;
    cursor = { ...context, location: next.location };
    if (skip.has(next.location)) continue;
    const file = next.choices.find((s) => s.kind === current.kind && !s.stremio && !s.viaDebrid
      && languageRank(s, context.audioLanguage) >= 0
      && canDownload(s.kind, s.source) && permanentSource({ kind: s.kind, url: s.source }, s.torrent));
    if (!file) break;
    signal.throwIfAborted();
    const download = await backend.downloadStream({
      location: next.location, title: next.title, year: current.year, poster: current.meta?.poster ?? null,
      filename: file.filename, quality: file.quality, kind: file.kind, source: file.source,
    }, file.source);
    saveOfflineTracks(download.id, next.location, tracks);
    skip.add(next.location);
    added++;
  }
  return added;
}
