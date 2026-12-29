import { profileKey } from "@/lib/profile";
import { t } from "@/i18n";
import { audioHints, sameAudioLanguage } from "./episodeAudio";
import { chromecastSupport, type AddonStream, type SeriesVideo } from "./openStreams";

const key = profileKey("kinora.streams.order");
export type SourceOrder = "default" | "cached" | "cast" | "size" | "https" | "fast" | "original" | "battery";
type Episode = Pick<SeriesVideo, "season" | "episode">;
type Context = { episode?: Episode | null; language?: string };

export function savedOrder(): SourceOrder {
  try {
    const order = localStorage.getItem(key);
    if (order === "cached" || order === "size" || order === "cast" || order === "https"
      || order === "fast" || order === "original" || order === "battery") return order;
  } catch { /* Use the provider's ranking. */ }
  return "default";
}

export function saveOrder(order: SourceOrder) {
  try { localStorage.setItem(key, order); } catch { /* Keep it for this view. */ }
}

export function languageRank(stream: Pick<AddonStream, "filename" | "codecs"> & Partial<Pick<AddonStream, "title" | "name" | "audioLanguages">>, language?: string) {
  if (!language) return 0;
  if (stream.audioLanguages?.length) {
    return stream.audioLanguages.some(value => sameAudioLanguage(value, language)) ? 2 : -1;
  }
  const text = [stream.filename, stream.title, stream.name, stream.codecs].join(" ");
  const hints = audioHints(text);
  if (hints.some((hint) => sameAudioLanguage(hint, language))) return 2;
  if (/\b(?:multi|dual)(?:[ ._-]?audio)?\b/i.test(text)) return 1;
  return hints.length ? -1 : 0;
}

// Leave unlabelled files and season packs to the native file selector.
export function episodeRank(source: AddonStream, episode?: Episode | null) {
  if (!episode) return 0;
  if (source.stremio) {
    const [, season, number] = source.stremio.video.split(":");
    if (Number(season) !== episode.season || Number(number) !== episode.episode) return -1;
  }
  const matches = [...source.filename.matchAll(/(?:^|[^a-z0-9])(?:s(\d{1,3})[ ._-]*e|(\d{1,2})x)(\d{1,4})(?!\d)/gi)];
  if (!matches.length) return source.stremio ? 1 : 0;
  return matches.some((m) => Number(m[1] ?? m[2]) === episode.season && Number(m[3]) === episode.episode) ? 1 : -1;
}

function height(source: AddonStream) {
  const match = [source.quality, source.filename].join(" ").match(/\b(4k|2160|1440|1080|720|576|480|360)p?\b/i)?.[1];
  return match?.toLowerCase() === "4k" ? 2160 : Number(match) || 0;
}

function scores(s: AddonStream, order: SourceOrder, cached: boolean) {
  const size = s.size && s.size > 0 ? s.size : Infinity;
  const direct = s.kind === "direct";
  const cast = () => ({ likely: 0, unknown: 1, unsupported: 2 })[chromecastSupport(s)];
  switch (order) {
    case "size": return [size];
    case "cached": return [cached ? 0 : 1];
    case "cast": return [cast()];
    case "https": return [direct ? 0 : 1];
    case "fast": return [cached ? 0 : direct ? 1 : 2, size];
    case "original": return [/\bremux\b/i.test(s.filename) ? 0 : 1, -height(s), -(s.size ?? 0)];
    case "battery": return [direct || cached ? 0 : 1, cast(), height(s) > 1080 ? 1 : 0, size];
    default: return [];
  }
}

// A stable tie preserves the provider's ranking or the previous episode's format.
export function orderedSources(sources: AddonStream[], order: SourceOrder, cached: (s: AddonStream) => boolean, context: Context = {}) {
  return sources.map((source) => ({
    source, episode: episodeRank(source, context.episode), language: languageRank(source, context.language),
    scores: scores(source, order, ["fast", "cached", "battery"].includes(order) && cached(source)),
  })).filter((a) => a.episode >= 0).sort((a, b) => {
    if (a.language !== b.language) return b.language - a.language;
    if (a.episode !== b.episode) return b.episode - a.episode;
    for (const [i, score] of a.scores.entries()) if (score !== b.scores[i]) return score - b.scores[i]!;
    return 0;
  }).map((row) => row.source);
}

export function recommendation(s: AddonStream, order: SourceOrder, cached: boolean, context: Context) {
  const reasons = [];
  if (episodeRank(s, context.episode) === 1) reasons.push(t("Episode matches"));
  const language = languageRank(s, context.language);
  if (language === 2) reasons.push(t("Preferred audio indicated"));
  if (language < 0) reasons.push(t("Check audio language"));
  if (cached) reasons.push(t("Reported cached on Real-Debrid"));
  else if (s.kind === "direct") reasons.push("HTTPS");
  if (order === "battery" || order === "cast") {
    if (chromecastSupport(s) === "likely") reasons.push(t("Likely direct playback"));
  }
  if (order === "original" && /\bremux\b/i.test(s.filename)) reasons.push("Remux");
  if (height(s)) reasons.push(height(s) + "p");
  if (order === "size" || order === "fast" || order === "battery") {
    if (s.size) reasons.push(t("File size considered"));
  }
  return reasons.join(" · ") || t("Provider order");
}
