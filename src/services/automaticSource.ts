import { t } from "@/i18n";
import type { SavedStream, StreamReplay } from "@/types/api";
import { sameAudioLanguage } from "./episodeAudio";
import { chromecastSupport, type AddonStream, type SeriesVideo } from "./openStreams";
import { learnedFormats, videoHeight, type PlayPreferences } from "./playPreferences";
import { cloudSourceKey, sameSource } from "./savedStreams";
import { episodeRank, languageRank } from "./sourceOrder";

type Context = {
  episode: Pick<SeriesVideo, "season" | "episode"> | null;
  imdbVideo?: string;
  cached: (stream: AddonStream) => boolean;
  verifiedKey?: string;
  audio?: string;
  keepAudio?: boolean;
  subtitles?: string;
  bookmark?: SavedStream;
  replay?: StreamReplay | null;
  failedReplay?: boolean;
};
export type Choice = {
  stream: AddonStream;
  viaDebrid: boolean;
  reason: string;
  preferred: boolean;
};

// Only compare releases returned for a single catalogue entry. Even within
// that entry, an explicit alternate cut is not interchangeable with another
// cut or an unmarked file. The native duration check stays in effect too.
function edition(name: string) {
  const text = name.replaceAll("_", " ");
  return [
    /\bextended\b/i, /\bdirector['’]?s?[ .-]+cut\b/i, /\btheatrical\b/i, /\bunrated\b/i,
    /\bfinal[ .-]+cut\b/i, /\bspecial[ .-]+edition\b/i, /\buncut\b/i, /\bremix\b/i,
    /\bIMAX\b/i, /\buncensored\b/i, /\b(?:fan|alternate)[ .-]?(?:edit|cut)\b/i,
  ].map((pattern) => Number(pattern.test(text))).join("");
}

function urlName(url: string) {
  const name = url.split(/[?#]/, 1)[0]?.split("/").pop() ?? "";
  try { return decodeURIComponent(name); } catch { return name; }
}

function previousName(replay: StreamReplay) {
  return replay.kind === "direct" ? urlName(replay.url) : replay.filename;
}

function sameReplay(stream: AddonStream, replay: StreamReplay) {
  switch (replay.kind) {
    case "direct": return stream.url === replay.url;
    case "stremio": return stream.stremio?.addon === replay.addon && stream.stremio.key === replay.key
      && stream.stremio.video === replay.video;
    case "torrent": return cloudSourceKey(stream)?.split("/")[0] === replay.hash && stream.filename === replay.filename;
    case "debrid": return stream.kind === "torrent" && stream.filename === replay.filename.split("/").pop();
  }
}

function eligible(s: AddonStream, labels: string, context: Context, cloud: boolean) {
  if (s.stremio && s.stremio.video !== context.imdbVideo) return false;
  if (episodeRank(s, context.episode) < 0) return false;
  if (/\b(?:trailer|featurette|bonus[ .-]features|sample\.(?:mp4|mkv|avi|webm))\b/i.test(labels)) return false;
  // Ambiguous multi-episode releases may need a manual file/scene choice.
  if (/\b(?:s\d+[ .-]*e|\d{1,2}x)\d+(?:[ .-]?[ex]\d+|-\d{1,2})\b/i.test(labels)) return false;
  for (const m of labels.matchAll(/\b(?:s(\d{1,3})[ .-]*e|(\d{1,2})x)(\d{1,4})(?!\d)/gi)) {
    if (!context.episode || Number(m[1] ?? m[2]) !== context.episode.season
        || Number(m[3]) !== context.episode.episode) return false;
  }
  // An add-on key resolves to HTTPS natively. Only a reported magnet can
  // be checked against existing cloud files, never opened on the local peer.
  if (s.kind === "torrent") return cloud && !!cloudSourceKey(s) && !s.stremio;
  if (s.stremio) return true;
  try {
    const url = new URL(s.url);
    return url.protocol === "https:" && !url.username && !url.password && !/\.torrent$/i.test(url.pathname);
  } catch { return false; }
}

function formatHints(s: AddonStream) {
  const name = [s.filename, s.quality, s.codecs, s.title].join(" ").replaceAll("_", " ");
  const vision = /\b(?:dovi|dv|dolby[ .-]?vision)\b/i.test(name);
  const hdr = vision || /\b(?:hdr(?:10)?|hlg)\b/i.test(name);
  const surround = /\b(?:[57][ .]1|[68]ch|atmos|truehd|dts(?:-hd)?)\b/i.test(name);
  const stereo = /\b(?:stereo|2[ .]0|2ch)\b/i.test(name);
  return { vision, hdr, surround, stereo };
}

// Sorted input is the viewer's filtered list. Ties keep that ordering.
// Always return a frozen-in-time shortlist for a single explicit Play.
export function automaticSources(streams: AddonStream[], context: Context, prefs: PlayPreferences): Choice[] {
  const learned = learnedFormats(prefs.learn);
  const previous = context.replay ? previousName(context.replay) : context.bookmark?.filename;
  const cut = previous ? edition(previous) : undefined;
  const ranked = [];
  for (const stream of streams) {
    const verified = !!context.verifiedKey && cloudSourceKey(stream) === context.verifiedKey;
    const cloud = verified || !!stream.stremio?.cached || context.cached(stream);
    const path = stream.kind === "direct" && !stream.stremio ? urlName(stream.url) : "";
    const labels = [stream.filename, stream.title, path].join(" ").replaceAll("_", " ");
    if (!eligible(stream, labels, context, cloud) || (!cloud && prefs.delivery === "cloudOnly")) continue;
    if (prefs.maxGiB !== "any" && (!stream.size || stream.size > Number(prefs.maxGiB) * 1024 ** 3)) continue;
    const variant = edition(labels);
    if (cut !== undefined && cut !== variant) continue;
    // RD keeps the transfer and file IDs, while a catalogue magnet has a
    // hash. A matching filename is only a hint, never a proof of identity.
    const matches = !!context.replay && sameReplay(stream, context.replay);
    if (matches && context.failedReplay) continue;
    const exact = matches && context.replay?.kind !== "debrid";
    const saved = !!context.bookmark && sameSource(context.bookmark, stream);
    const audio = prefs.languages ? languageRank(stream, context.audio) : 0;
    if (context.keepAudio && audio < 0) continue;
    const text = prefs.languages && !!context.subtitles && !!stream.subtitleLanguages?.some(lang =>
      sameAudioLanguage(lang, context.subtitles!));
    const { hdr, vision, surround, stereo } = formatHints(stream);
    const display = prefs.display === "auto" ? 0 : prefs.display === "sdr" ? (hdr ? -1 : 0)
      : Number(prefs.display === "hdr" ? hdr : vision);
    const sound = prefs.sound === "auto" ? 0 : Number(prefs.sound === "surround" ? surround : stereo);
    const support = chromecastSupport(stream);
    const compatibility = prefs.compatibility ? ({ likely: 1, unknown: 0, unsupported: -1 })[support] : 0;
    const height = videoHeight(stream);
    const resolution = prefs.resolution === "auto" ? 0 : height === Number(prefs.resolution) ? 2
      : height && height < Number(prefs.resolution) ? 1 : 0;
    const history = learned(stream, cloud);
    const reasons = [verified ? t("RD+ · Verified") : cloud ? t("RD+ · Reported") : "HTTPS"];
    if (exact) reasons.push(t("Last source"));
    else if (saved) reasons.push(t("Saved source"));
    else if (matches) reasons.push(t("Same filename as last time"));
    if (audio === 2) reasons.push(stream.audioLanguages?.length ? t("Audio listed by provider") : t("Audio suggested by filename"));
    if (audio < 0) reasons.push(t("Check audio language"));
    if (text) reasons.push(t("Subtitles listed by provider"));
    if (compatibility > 0) reasons.push(t("Likely direct playback"));
    const hints = [height ? height + "p" : "", vision ? "Dolby Vision" : hdr ? "HDR" : "",
      surround ? t("Surround") : stereo ? t("Stereo") : ""].filter(Boolean);
    if (hints.length) reasons.push(t("Suggested format · {format}", { format: hints.join(" ") }));
    if (history) reasons.push(t("Similar format played before"));
    const scores = [
      Number(exact), Number(saved), Number(verified), audio, Number(text), Number(matches), compatibility, display,
      resolution, sound, Number(prefs.delivery === "direct" ? !cloud : cloud), history,
    ];
    ranked.push({ stream, variant, viaDebrid: stream.kind === "torrent", reason: reasons.join(" · "),
      preferred: exact || saved, scores });
  }
  ranked.sort((a, b) => {
    for (const [i, score] of a.scores.entries()) if (score !== b.scores[i]) return b.scores[i]! - score;
    return 0;
  });
  const result: Choice[] = [];
  const seen = new Set<string>();
  for (const row of ranked) {
    if (row.variant !== ranked[0]?.variant) continue;
    const id = cloudSourceKey(row.stream) ?? row.stream.url;
    if (seen.has(id)) continue;
    seen.add(id);
    const { stream, viaDebrid, reason, preferred } = row;
    result.push({ stream, viaDebrid, reason, preferred });
    if (result.length === 3) break;
  }
  return result;
}
