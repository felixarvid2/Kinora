import type { PlaybackSnapshot, Track } from "@/types/api";
import catalogue from "../../crates/kinora-core/src/subtitle_languages.json";

const names = new Map<string, string>();
for (const { codes, en, sv } of catalogue) {
  for (const value of [...codes, en, sv]) names.set(value.toLowerCase(), codes[0]!.toLowerCase());
}
for (const [name, code] of Object.entries({
  deutsch: "de", français: "fr", español: "es", castellano: "es", italiano: "it",
  português: "pt", русский: "ru", truefrench: "fr", latino: "es", jap: "ja",
})) names.set(name, code);

function tag(raw?: string | null) {
  const value = raw?.trim().toLowerCase();
  if (!value || /^(und|unk|mul|zxx|unknown)$/.test(value)) return;
  const known = names.get(value);
  if (known) return known;
  if (!/^[a-z]{2,3}([_-][a-z0-9]+)*$/.test(value)) return;
  const [base, ...region] = value.split(/[-_]/);
  return [names.get(base!) ?? base, ...region].join("-").toLowerCase();
}

export function sameAudioLanguage(a: string, b: string) {
  return (tag(a) ?? a).split("-")[0] === (tag(b) ?? b).split("-")[0];
}

// Restrict short codes in filenames. Many valid ISO codes are ordinary words,
// release tags or container names (IT, NO, TS, HD, AV).
const shortCode = /^(?:en|sv|da|fi|de|fr|es|pt|ja|ko|zh|ru|pl|nl|ar|tr|uk|cs|hu|el|ta|te|th|vi)$/i;
export function audioHints(filename: string): string[] {
  const hints = new Set<string>();
  const text = filename.split(/[?#]/, 1)[0]!.replace(/%20|_/gi, " ")
    .replace(/^.*?\b(?:s\d{1,3}e\d{1,4}|\d{1,3}x\d{1,4})\b/i, "")
    .replace(/\.(?:mkv|avi|mp4|ts|mov|webm)$/i, "");
  const tokens = text.toLowerCase().split(/[^\p{L}\d]+/u);
  const subtitle = /^(?:subs?|subtitles?|subbed|undertexter?|srt|vtt|cc|sdh|text)$/;
  for (const [i, token] of tokens.entries()) {
    if (token.length < 3 && !shortCode.test(token)) continue;
    if (subtitle.test(tokens[i - 1] ?? "") || subtitle.test(tokens[i + 1] ?? "")) continue;
    const language = names.get(token);
    if (language) hints.add(language);
  }
  return [...hints];
}

export function audioLanguage(track: Track): string | undefined {
  if (!tag(track.language) && /svenskt tal/i.test(track.title ?? "")) return "sv";
  return tag(track.language) ?? names.get(track.title?.trim().toLowerCase() ?? "")
    ?? audioHints(track.title ?? "")[0];
}

export function playingLanguage(s: PlaybackSnapshot) {
  const track = s.tracks.find((t) => t.kind === "audio" && t.id === s.audioTrack)
    ?? s.tracks.find((t) => t.kind === "audio" && t.selected);
  return track && audioLanguage(track);
}

export type AudioRole = "main" | "description" | "commentary";
export function audioRole(track: Pick<Track, "title" | "visualImpaired">): AudioRole {
  const title = track.title ?? "";
  if (/commentary|kommentarspår|regissörskommentar/i.test(title)) return "commentary";
  if (track.visualImpaired || /audio[ ._-]?description|descriptive audio|syntolkning|\bAD\b/i.test(title)) return "description";
  return "main";
}

// Regional tags are compatible with the unqualified language. Two explicitly
// different variants require a choice, e.g. Portuguese from Brazil vs Portugal.
export function compatibleTrackLanguage(a: string, b: string) {
  return a === b || (sameAudioLanguage(a, b) && (!a.includes("-") || !b.includes("-")));
}

export function dubbed(track: Track) {
  return /\b(?:dub|dubbed|dubbing|dubbad|dubbning|svenskt tal)\b/i.test(track.title ?? "");
}

export function matchingAudio(s: PlaybackSnapshot, wanted: string, role: AudioRole = "main", preferDub?: boolean) {
  const matches = s.tracks.filter((track) => track.kind === "audio"
    && compatibleTrackLanguage(audioLanguage(track) ?? "", wanted) && audioRole(track) === role);
  function rank(track: Track) {
    return (preferDub !== undefined && dubbed(track) === preferDub ? 8 : 0)
      + (audioLanguage(track) === wanted ? 4 : 0)
      + (track.id === s.audioTrack ? 2 : 0) + (track.default ? 1 : 0);
  }
  return matches.sort((a, b) => rank(b) - rank(a))[0];
}
