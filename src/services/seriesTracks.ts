import { profileKey } from "@/lib/profile";
import { languageKey } from "@/lib/languages";
import type { PlaybackSnapshot, PlayerCommand, Track } from "@/types/api";
import { parseStreamLocation } from "./streamResume";

type Choice = { language: string; forced: boolean; sdh: boolean };
type Preferences = { audio?: Choice | null; subtitle?: Choice | null };

function preferenceKey(location: string | null) {
  const item = location && parseStreamLocation(location);
  if (!item || !item.episode) return;
  return profileKey("kinora.seriesTracks.v1.") + JSON.stringify([item.provider, item.itemId]);
}

function choice(track: Track): Choice | undefined {
  const language = languageKey(track.language || "");
  if (!/^[a-z]{2,3}(-[a-z0-9]+)*$/.test(language) || ["und", "unk", "mul", "zxx"].includes(language)) return;
  return { language, forced: track.forced, sdh: !!track.hearingImpaired };
}

// Only explicit user selections are remembered. Track IDs, titles and external
// file names belong to one file and must never be reused in another episode.
export function rememberTrack(s: PlaybackSnapshot, command: PlayerCommand) {
  if (command.type !== "set_audio_track" && command.type !== "set_subtitle_track") return;
  const key = preferenceKey(s.location);
  if (!key) return;
  const kind = command.type === "set_audio_track" ? "audio" : "subtitle";
  const track = s.tracks.find((t) => t.kind === kind && t.id === command.id);
  const preference = track && choice(track);
  try {
    const saved: Preferences = JSON.parse(localStorage.getItem(key) || "{}");
    saved[kind] = command.id == null ? null : preference;
    localStorage.setItem(key, JSON.stringify(saved));
  } catch { /* Playback is independent of WebView storage. */ }
}

export function seriesTracks(s: PlaybackSnapshot, start: number): PlayerCommand[] {
  const key = preferenceKey(s.location);
  // A checkpoint has more specific track and delay information.
  if (!key || start > 0) return [];
  let saved: Preferences;
  try { saved = JSON.parse(localStorage.getItem(key) || "{}"); } catch { return []; }
  const commands: PlayerCommand[] = [];
  for (const kind of ["audio", "subtitle"] as const) {
    const wanted = saved?.[kind];
    if (wanted === undefined) continue;
    const matches = s.tracks.filter((track) => {
      if (track.kind !== kind || !wanted) return false;
      const candidate = choice(track);
      return candidate && candidate.language === wanted.language && candidate.forced === wanted.forced;
    });
    const track = matches.find((t) => !!t.hearingImpaired === wanted?.sdh) ?? matches[0];
    if (wanted && !track) continue;
    const id = track?.id ?? null;
    if (id !== (kind === "audio" ? s.audioTrack : s.subtitleTrack)) {
      commands.push({ type: kind === "audio" ? "set_audio_track" : "set_subtitle_track", id });
    }
  }
  return commands;
}
