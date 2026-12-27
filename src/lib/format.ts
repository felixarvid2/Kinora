import { t, tn } from "@/i18n";
import { languageFromTitle, languageName, withoutLanguagePrefix } from "./languages";

export { languageName } from "./languages";

/** `3725.4` → `1:02:05`; `65` → `1:05`. Negative and invalid input give `0:00`. */
export function formatTime(seconds: number | null | undefined): string {
  if (seconds == null || !Number.isFinite(seconds) || seconds < 0) return "0:00";
  const total = Math.floor(seconds);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const ss = String(s).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

/** File name without directories or extension; URLs keep their last segment. */
export function displayName(location: string): string {
  const clean = location.split(/[?#]/)[0] ?? location;
  const last = clean.split(/[\\/]/).filter(Boolean).pop() ?? location;
  let decoded = last;
  try {
    decoded = decodeURIComponent(last);
  } catch {
    /* keep the raw segment */
  }
  return decoded.replace(/\.[a-z0-9]{2,4}$/i, "") || location;
}

/** Track label such as `English · Surround 5.1 · EAC3 5.1`. */
export function trackLabel(track: {
  kind?: string;
  id?: number;
  default?: boolean;
  hearingImpaired?: boolean;
  title: string | null;
  language: string | null;
  codec: string | null;
  channels: number | null;
  external: boolean;
  forced: boolean;
}): string {
  const parts: string[] = [];
  const subtitle = track.kind === "subtitle";
  const title = track.title?.trim();
  const tag = track.language?.trim();
  const language = tag && !/^(?:und|unknown|unk)$/i.test(tag) ? languageName(tag) : null;
  const titleLanguage = subtitle && !language && title ? languageFromTitle(title) : null;
  const label = language ?? titleLanguage;
  if (label) parts.push(label);
  else if (subtitle) parts.push(t("Unknown language"));
  if (subtitle && track.id != null) parts.push("#" + track.id);
  const detail = title && language && tag ? withoutLanguagePrefix(title, tag) : title;
  if (detail && ![tag, label, track.codec].some((value) => value?.toLowerCase() === detail.toLowerCase())
    && !(titleLanguage && languageName(detail) === titleLanguage)) parts.push(detail);
  if (subtitle && track.hearingImpaired && !/\b(SDH|CC|hearing.impaired)\b/i.test(title ?? "")) parts.push("SDH");
  const tech = [track.codec?.toUpperCase(), channelLabel(track.channels)].filter(Boolean).join(" ");
  if (tech) parts.push(tech);
  if (subtitle && track.default) parts.push(t("Default track"));
  if (subtitle && track.forced) parts.push(t("Selected dialogue only"));
  else if (track.forced) parts.push(t("Forced"));
  if (track.external) parts.push(t("External"));
  return parts.join(" · ") || t("Unknown");
}

function channelLabel(channels: number | null): string | null {
  if (!channels) return null;
  return ({ 1: t("Mono"), 2: t("Stereo"), 6: "5.1", 8: "7.1" } as Record<number, string>)[channels] ?? `${channels}ch`;
}

/** `1700000000` → a short relative description such as `3 days ago`. */
export function relativeTime(unixSeconds: number, now = Date.now() / 1000): string {
  // A stored row can hold anything (a timestamp from a network server, a value
  // written by an older version), so a value that is not a number is shown like
  // the present rather than as "Infinity years ago".
  if (!Number.isFinite(unixSeconds) || !Number.isFinite(now)) return t("just now");
  // A clock that is ahead of the timestamp (clock skew, or a network server whose
  // clock is wrong) leaves the difference negative; "just now" is the closest the
  // elapsed form can say for a date that is not in the past.
  const diff = Math.max(0, now - unixSeconds);
  if (diff < 60) return t("just now");
  const units: [number, (n: number) => string][] = [
    [60 * 60 * 24 * 365, (n) => tn(n, "{n} year ago", "{n} years ago")],
    [60 * 60 * 24 * 30, (n) => tn(n, "{n} month ago", "{n} months ago")],
    [60 * 60 * 24 * 7, (n) => tn(n, "{n} week ago", "{n} weeks ago")],
    [60 * 60 * 24, (n) => tn(n, "{n} day ago", "{n} days ago")],
    [60 * 60, (n) => tn(n, "{n} hour ago", "{n} hours ago")],
    [60, (n) => tn(n, "{n} minute ago", "{n} minutes ago")],
  ];
  for (const [size, describe] of units) {
    if (diff >= size) return describe(Math.floor(diff / size));
  }
  return t("just now");
}
