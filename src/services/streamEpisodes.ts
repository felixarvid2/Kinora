import {
  episodeCode, episodeOrder, fetchAddonManifest, fetchAddonMeta, fetchAddonStreams,
  parseAddonMeta, parseAddonStreams, PLUGIN_ADDON_URL, storedAddonUrl,
  type AddonStream, type SeriesVideo,
} from "./openStreams";
import { languageRank, orderedSources, safeEpisodeFile, savedOrder } from "./sourceOrder";
import { audioHints } from "./episodeAudio";
import { backend } from "./backend";
import { addonSources, videoIdFor } from "./stremio";
import { availability, preferCached, sourceHashes, torrentHash } from "./rdPlus";
import { playPreferences } from "./playPreferences";
import { preferences } from "./seriesTracks";
import type { Selection } from "./savedStreams";
import { loadStreamPlugin } from "./streamPlugin";
import { parseStreamLocation, streamLocation } from "./streamResume";
import { upcoming } from "./episodeDates";

// Only keep matching hints and series metadata while the episode plays.
// An expiring link or a torrent's loopback address cannot play the next file.
export type EpisodeContext = Pick<Selection,
  "location" | "stremio" | "addonId" | "viaDebrid" | "automatic" | "baseUrl" | "meta" | "year" | "quality" | "kind" | "filename" | "container" | "codecs" | "torrent"
> & { audioLanguage?: string };

export function nextEpisode(videos: SeriesVideo[], current: Pick<SeriesVideo, "season" | "episode">) {
  const ordered = videos.filter((v) => Number.isInteger(v.season) && Number.isInteger(v.episode)
    && v.season >= 0 && v.episode >= 0 && !!v.id).sort(episodeOrder);
  const here = ordered.find((v) => v.season === current.season && v.episode === current.episode);
  if (!here) return;
  // Specials form their own sequence. Never jump back to them after the finale.
  const next = ordered.find((v) => v.id !== here.id && (
    (v.season === here.season && v.episode > here.episode)
    || (here.season > 0 && v.season > here.season)
  ));
  // If the immediate next episode has not aired, do not jump over it.
  return next && !upcoming(next) ? next : undefined;
}

type Hints = Pick<EpisodeContext, "audioLanguage" | "kind" | "quality" | "filename" | "container" | "codecs">;

function format(source: Hints) {
  const text = [source.quality, source.filename, source.codecs].join(" ").toLowerCase();
  const resolution = text.match(/\b(4k|2160p?|1440p?|1080p?|720p?|576p?|480p?|360p?|240p?)\b/)?.[1];
  return {
    height: resolution === "4k" ? 2160 : parseInt(resolution ?? "", 10),
    container: (source.container || source.filename.match(/\.(\w{2,5})$/)?.[1])?.toLowerCase(),
    video: /hevc|[xh]\.?265/.test(text) ? "hevc" : /avc|[xh]\.?264/.test(text) ? "avc" : text.match(/av1|vp9/)?.[0],
    audio: text.match(/eac3|ac3|aac|dts|opus/)?.[0],
    release: source.filename.match(/-([\w]+)(?:\[.*\])?(?:\.\w{2,5})?$/)?.[1]?.toLowerCase(),
  };
}

export function episodeLanguage(previous: Hints) {
  if (previous.audioLanguage) return previous.audioLanguage;
  const hints = audioHints(previous.filename);
  return hints.length === 1 ? hints[0] : undefined;
}

export function nextAudioLanguage(current: EpisodeContext, location: string) {
  const { override, defaults } = preferences(current.location);
  return preferences(location).override?.audio?.language
    ?? (override?.audio !== undefined ? defaults?.audio?.language : episodeLanguage(current));
}

export function similarSources(previous: Hints, streams: AddonStream[]) {
  const wanted = format(previous);
  const language = episodeLanguage(previous);
  return streams.map((stream) => {
    const candidate = format(stream);
    const distance = Math.abs(wanted.height - candidate.height);
    const sameQuality = previous.quality && previous.quality.toLowerCase() === stream.quality.toLowerCase();
    const matches = (["video", "audio", "container", "release"] as const)
      .filter((key) => wanted[key] && wanted[key] === candidate[key]).length;
    return {
      stream, language: languageRank(stream, language), sameKind: stream.kind === previous.kind,
      distance: Number.isFinite(distance) ? distance : sameQuality ? 0 : 10000,
      matches,
    };
  }).sort((a, b) => b.language - a.language || Number(b.sameKind) - Number(a.sameKind)
    || a.distance - b.distance || b.matches - a.matches).map((s) => s.stream);
}

// A one-tap start must stay within the same constraints at EOF. In
// particular, inheriting viaDebrid alone would enqueue a new transfer.
async function automaticNext(current: EpisodeContext, streams: AddonStream[], location: string,
  video: SeriesVideo, imdbVideo: string | undefined, signal: AbortSignal) {
  const hashes = current.viaDebrid ? sourceHashes(streams) : [];
  const hits = hashes.length ? backend.debridProvider().then(provider => {
    signal.throwIfAborted();
    return availability({ provider }, hashes);
  }) : new Set<string>();
  const [{ automaticSources }, cached, replay] = await Promise.all([
    import("./automaticSource"), hits, backend.streamReplay(location),
  ]);
  signal.throwIfAborted();
  const prefs = playPreferences();
  const tracks = preferences(location);
  const audio = tracks.specific?.language ?? episodeLanguage(current);
  return automaticSources(streams, {
    episode: video, imdbVideo, replay, audio, keepAudio: !!audio, subtitles: tracks.subtitle?.language,
    cached: s => cached.has(torrentHash(s) ?? ""),
  }, prefs).slice(0, prefs.retry ? 3 : 1).map(choice => choice.stream);
}

export async function resolveNextEpisode(current: EpisodeContext, signal: AbortSignal) {
  const key = parseStreamLocation(current.location);
  if (!key?.episode) return null;
  let meta = current.meta;
  let video = meta && nextEpisode(meta.videos ?? [], key.episode);
  if (meta && !video) return null;

  // Streams unmounts when the player opens. Use a private plugin instance,
  // leaving the browsing page's virtual add-on and selected provider alone.
  const addon = current.baseUrl;
  const plugin = !addon || addon === PLUGIN_ADDON_URL ? await loadStreamPlugin() : null;
  const base = addon ?? storedAddonUrl();
  signal.throwIfAborted();
  if (plugin) {
    const manifest = plugin.api.manifest();
    if (!manifest || typeof manifest !== "object" || !("id" in manifest) || manifest.id !== key.provider) throw new Error("Stream provider changed");
    meta ??= parseAddonMeta(await plugin.api.meta("series", key.itemId), "series");
  } else {
    if (base === PLUGIN_ADDON_URL || (await fetchAddonManifest(base, signal)).id !== key.provider) {
      throw new Error("Stream provider unavailable");
    }
    meta ??= await fetchAddonMeta(base, "series", key.itemId, signal);
  }
  signal.throwIfAborted();
  video ??= nextEpisode(meta.videos ?? [], key.episode);
  if (!video) return null;
  const title = [meta.name, episodeCode(video.season, video.episode), video.title].filter(Boolean).join(" · ");
  const location = streamLocation(key.provider, { id: key.itemId, type: "series", name: meta.name }, video);
  const preferredAudio = nextAudioLanguage(current, location);
  // Do not infer the same exception again from the old episode's filename.
  if (preferences(current.location).override?.audio !== undefined && !preferredAudio) {
    current = { ...current, filename: "", audioLanguage: undefined };
  } else if (preferredAudio) current = { ...current, audioLanguage: preferredAudio };
  const safe = (s: AddonStream) => safeEpisodeFile(s.filename, s.url, s.title, video);
  const images = [video.thumbnail, meta.background, meta.poster];
  if (current.addonId) {
    // Stay on the same add-on and transport. A cloud episode must never
    // cause local peer traffic, even if a later episode has no cache hits.
    const installed = await backend.stremioList();
    const addon = installed.find((a) => a.id === current.addonId);
    const id = current.stremio?.video.split(":")[0];
    const next = id ? `${id}:${video.season}:${video.episode}` : videoIdFor(meta, meta, video);
    if (!addon || !next) return null;
    signal.throwIfAborted();
    const results = await addonSources(addon, next, false, signal);
    signal.throwIfAborted();
    const matching = similarSources(current, results.filter((s) => safe(s) && s.kind === current.kind
      && (!current.stremio?.cached || s.stremio?.cached)));
    const ordered = orderedSources(matching, savedOrder(), (s) => !!s.stremio?.cached,
      { episode: video, language: episodeLanguage(current) });
    const allowed = current.automatic ? await automaticNext(current, ordered, location, video, next, signal) : ordered;
    const choices: Selection[] = allowed.map((s) => ({
      automatic: current.automatic,
      ...s, source: s.url, torrent: s.kind === "torrent", viaDebrid: current.viaDebrid,
      title, location, year: current.year, images, meta, baseUrl: plugin ? PLUGIN_ADDON_URL : base,
    }));
    return { title, location, choices };
  }
  const { streams } = plugin
    ? parseAddonStreams(await plugin.api.streams("series", video.id))
    : await fetchAddonStreams(base, "series", video.id, signal);
  signal.throwIfAborted();
  // Real-Debrid playback must never silently open a local BitTorrent session.
  const candidates = current.viaDebrid
    ? streams.filter((s) => s.kind === "torrent" && s.url.startsWith("magnet:?"))
    : streams.filter((s) => current.torrent || s.kind !== "torrent");
  const ordered = orderedSources(similarSources(current, candidates.filter(safe)), savedOrder(), () => false,
    { episode: video, language: episodeLanguage(current) });
  const preferred = current.automatic
    ? await automaticNext(current, ordered, location, video, videoIdFor(meta, meta, video), signal)
    : current.viaDebrid ? await preferCached(ordered, signal) : ordered;
  // A cache hit for a different dub should not outrank a language match.
  const language = episodeLanguage(current);
  if (!current.automatic && current.viaDebrid && language) {
    const rank = new Map(preferred.map((stream) => [stream, languageRank(stream, language)]));
    preferred.sort((a, b) => rank.get(b)! - rank.get(a)!);
  }
  signal.throwIfAborted();
  const choices: Selection[] = preferred.map((s) => ({
    viaDebrid: current.viaDebrid, automatic: current.automatic,
    title, location, year: current.year, images, meta, baseUrl: plugin ? PLUGIN_ADDON_URL : base,
    kind: s.kind, quality: s.quality, filename: s.filename, container: s.container, codecs: s.codecs,
    source: s.url, torrent: s.kind === "torrent" && !!plugin,
  }));
  return { title, location, choices };
}
