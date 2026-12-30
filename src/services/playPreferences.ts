import { profileKey } from "@/lib/profile";
import type { PlaybackSnapshot } from "@/types/api";

export interface PlayPreferences {
  delivery: "cloud" | "direct" | "cloudOnly";
  resolution: "auto" | "720" | "1080" | "2160";
  maxGiB: "any" | "1" | "2" | "5" | "10" | "20" | "50";
  display: "auto" | "sdr" | "hdr" | "vision";
  sound: "auto" | "stereo" | "surround";
  compatibility: boolean;
  languages: boolean;
  retry: boolean;
  learn: boolean;
}

export const defaults: PlayPreferences = {
  delivery: "cloud", resolution: "auto", maxGiB: "any", display: "auto", sound: "auto",
  compatibility: false, languages: true, retry: true, learn: true,
};

const key = profileKey("kinora.streams.play.v1");
const playedKey = profileKey("kinora.streams.played.v1");

function option<T extends string>(value: unknown, fallback: T, options: T[]): T {
  return options.find((v) => v === value) ?? fallback;
}

export function playPreferences(): PlayPreferences {
  try {
    const raw = JSON.parse(localStorage.getItem(key) || "{}");
    return {
      delivery: option(raw.delivery, defaults.delivery, ["cloud", "direct", "cloudOnly"]),
      resolution: option(raw.resolution, defaults.resolution, ["auto", "720", "1080", "2160"]),
      maxGiB: option(raw.maxGiB, defaults.maxGiB, ["any", "1", "2", "5", "10", "20", "50"]),
      display: option(raw.display, defaults.display, ["auto", "sdr", "hdr", "vision"]),
      sound: option(raw.sound, defaults.sound, ["auto", "stereo", "surround"]),
      compatibility: raw.compatibility === true,
      languages: raw.languages !== false,
      retry: raw.retry !== false,
      learn: raw.learn !== false,
    };
  } catch { return { ...defaults }; }
}

export function savePlayPreferences(value: PlayPreferences) {
  try {
    localStorage.setItem(key, JSON.stringify(value));
    if (!value.learn) localStorage.removeItem(playedKey);
    return true;
  } catch { return false; }
}

// The only values retained for learning are coarse delivery, height and
// container categories. No title, link, hash, filename or account identifier.
type Format = { quality: string; container?: string; filename: string };
export function videoHeight(s: Format) {
  const match = [s.quality, s.filename].join(" ").replaceAll("_", " ")
    .match(/\b(4k|2160|1440|1080|720|576|480|360)p?\b/i)?.[1];
  return match?.toLowerCase() === "4k" ? 2160 : Number(match) || 0;
}

function pattern(s: Format, cloud: boolean) {
  const container = s.container?.toLowerCase();
  const format = container && /^(mp4|m4v|mov|webm|mkv)$/.test(container) ? container : "other";
  return [cloud ? "cloud" : "direct", videoHeight(s), format].join("/");
}

function recentFormats(): string[] {
  try {
    const values: unknown = JSON.parse(localStorage.getItem(playedKey) || "[]");
    return Array.isArray(values) ? values.filter((x): x is string =>
      typeof x === "string" && /^(cloud|direct)\/(0|360|480|576|720|1080|1440|2160)\/(mp4|m4v|mov|webm|mkv|other)$/.test(x)).slice(0, 16) : [];
  } catch { return []; }
}

export function learnedFormats(enabled: boolean) {
  const history = enabled ? recentFormats() : [];
  return (s: Format, cloud: boolean) => {
    const key = pattern(s, cloud);
    return history.filter((format) => format === key).length;
  };
}

// An accepted LOAD can still end in a decoder error. Wait for actual
// forward progress, including on the receiver, before adding one sample.
export function learnOnProgress(location: string, source: Format, cloud: boolean, start: number) {
  if (!playPreferences().learn) return;
  const format = pattern(source, cloud);
  let position = start;
  return (s: PlaybackSnapshot) => {
    if (s.location !== location || s.idle) return true;
    if (s.paused || s.buffering || !s.hasVideo || s.checkingResume || s.resumeReview
        || s.position < position || s.position > position + 10) {
      position = s.position;
      return false;
    }
    if (s.position - position < 1) return false;
    if (playPreferences().learn) {
      try { localStorage.setItem(playedKey, JSON.stringify([format, ...recentFormats().slice(0, 15)])); }
      catch { /* Playback is independent of storage. */ }
    }
    return true;
  };
}
