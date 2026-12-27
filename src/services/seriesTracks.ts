import { audioLanguage, matchingAudio } from "./episodeAudio";
import { profileKey } from "@/lib/profile";
import { languageKey } from "@/lib/languages";
import type { PlaybackSnapshot, PlayerCommand, Track } from "@/types/api";
import { parseStreamLocation } from "./streamResume";

type Choice = { language: string; forced: boolean; sdh: boolean };
type Preferences = {
  audio?: Choice | null;
  subtitle?: Choice | null;
  audioDelay?: number;
  subtitleDelay?: number;
  byEpisode?: Record<string, Choice | null>;
};

function preferenceKeys(location: string | null) {
  const item = location && parseStreamLocation(location);
  if (!item || !item.episode) return;
  return {
    series: profileKey("kinora.seriesTracks.v1.") + JSON.stringify([item.provider, item.itemId]),
    episode: item.episode.season + "/" + item.episode.episode,
  };
}

function choice(track: Track): Choice | undefined {
  const language = track.kind === "audio" ? audioLanguage(track) ?? "" : languageKey(track.language || "");
  if (!/^[a-z]{2,3}(-[a-z0-9]+)*$/.test(language) || ["und", "unk", "mul", "zxx"].includes(language)) return;
  return {
    language,
    forced: !!track.forced || /\bforced\b/i.test(track.title ?? ""),
    sdh: !!track.hearingImpaired || /\b(sdh|cc)\b/i.test(track.title ?? ""),
  };
}

// Only explicit user selections are remembered. Track IDs, titles and external
// file names belong to one file and must never be reused in another episode.
export function rememberTrack(s: PlaybackSnapshot, command: PlayerCommand) {
  if (command.type !== "set_audio_track" && command.type !== "set_subtitle_track"
    && command.type !== "set_audio_delay" && command.type !== "set_subtitle_delay") return;
  const key = preferenceKeys(s.location);
  if (!key) return;
  try {
    const saved: Preferences = JSON.parse(localStorage.getItem(key.series) || "{}") ?? {};
    if (command.type === "set_audio_delay" || command.type === "set_subtitle_delay") {
      if (!Number.isFinite(command.seconds)) return;
      saved[command.type === "set_audio_delay" ? "audioDelay" : "subtitleDelay"] = command.seconds;
    } else {
      const kind = command.type === "set_audio_track" ? "audio" : "subtitle";
      const track = s.tracks.find((t) => t.kind === kind && t.id === command.id);
      saved[kind] = command.id == null ? null : track && choice(track);
      if (kind === "audio") {
        saved.byEpisode ??= {};
        if (saved.audio === undefined) delete saved.byEpisode[key.episode];
        else saved.byEpisode[key.episode] = saved.audio;
      }
    }
    localStorage.setItem(key.series, JSON.stringify(saved));
  } catch { /* Playback is independent of WebView storage. */ }
}

export function seriesTracks(s: PlaybackSnapshot, start: number, previousAudio?: string): PlayerCommand[] {
  const key = preferenceKeys(s.location);
  if (!key) return [];
  // A resumed stream has its own subtitle checkpoint. Audio IDs, however,
  // are file-specific so the native player does not restore them for streams.
  let saved: Preferences = {};
  try { saved = JSON.parse(localStorage.getItem(key.series) || "{}") ?? {}; } catch { /* Storage is optional. */ }
  const commands: PlayerCommand[] = [];
  const specific = start > 0 ? saved.byEpisode?.[key.episode] : undefined;
  const audio = specific === undefined ? saved.audio : specific;
  const language = previousAudio ?? audio?.language;
  if (typeof language === "string") {
    const track = matchingAudio(s, language);
    if (track && track.id !== s.audioTrack) commands.push({ type: "set_audio_track", id: track.id });
  } else if (audio === null && s.audioTrack != null) {
    commands.push({ type: "set_audio_track", id: null });
  }
  // The checkpoint for this episode takes priority over series defaults.
  if (start > 0) return commands;
  if (typeof saved.audioDelay === "number" && Number.isFinite(saved.audioDelay) && saved.audioDelay !== s.audioDelay) {
    commands.push({ type: "set_audio_delay", seconds: saved.audioDelay });
  }
  if (typeof saved.subtitleDelay === "number" && Number.isFinite(saved.subtitleDelay) && saved.subtitleDelay !== s.subtitleDelay) {
    commands.push({ type: "set_subtitle_delay", seconds: saved.subtitleDelay });
  }
  const wanted = saved.subtitle;
  if (wanted === undefined) return commands;
  const matches = s.tracks.filter((track) => {
    if (track.kind !== "subtitle" || !wanted) return false;
    const candidate = choice(track);
    return candidate && candidate.language === wanted.language && candidate.forced === !!wanted.forced;
  });
  const track = matches.find((t) => choice(t)?.sdh === wanted?.sdh) ?? matches[0];
  const id = track?.id ?? null;
  if ((!wanted || track) && id !== s.subtitleTrack) commands.push({ type: "set_subtitle_track", id });
  return commands;
}
