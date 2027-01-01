import { audioLanguage, audioRole, dubbed, type AudioRole, compatibleTrackLanguage, matchingAudio } from "./episodeAudio";
import { profileKeyFor, saveProfile } from "./profileQueue";
import type { ProfileEntry } from "@/types/api";
import { profileKey } from "@/lib/profile";
import type { PlaybackSnapshot, PlayerCommand, Track } from "@/types/api";
import { parseStreamLocation } from "./streamResume";

type Choice = { language: string; role?: AudioRole; dubbed?: boolean; forced: boolean; sdh: boolean };
export type TrackPreferences = {
  /** Explicit choice for this open only, including a resumed title. */
  requestedAudio?: string;
  /** A replacement for the same playing file, not a different episode. */
  sameEpisode?: boolean;
  audio?: Choice | null;
  subtitle?: Choice | null;
  secondary?: Choice | null;
  audioDelay?: number;
  subtitleDelay?: number;
};
type Preferences = TrackPreferences & {
  overrides?: Record<string, TrackPreferences>;
  byEpisode?: Record<string, Choice | null>;
};

export type TrackKey = { series: string; episode: string };
export function preferenceKeys(location: string | null): TrackKey | undefined {
  const item = location && parseStreamLocation(location);
  if (!item) return;
  if (!item.episode) return {
    series: profileKey("kinora.movieTracks.v1.") + JSON.stringify([item.provider, item.itemId]),
    episode: "movie",
  };
  return {
    series: profileKey("kinora.seriesTracks.v1.") + JSON.stringify([item.provider, item.itemId]),
    episode: item.episode.season + "/" + item.episode.episode,
  };
}

export function choice(track: Track): Choice | undefined {
  const language = audioLanguage(track) ?? "";
  if (!/^[a-z]{2,3}(-[a-z0-9]+)*$/.test(language) || ["und", "unk", "mul", "zxx"].includes(language)) return;
  return {
    language,
    ...(track.kind === "audio" && audioRole(track) === "main" ? { dubbed: dubbed(track) } : {}),
    role: track.kind === "audio" ? audioRole(track) : undefined,
    forced: !!track.forced || /\b(forced|signs (?:&|and) songs|foreign parts only)\b/i.test(track.title ?? ""),
    sdh: !!track.hearingImpaired || /\b(sdh|cc|hearing[ ._-]impaired|closed captions|hörselskadade)\b/i.test(track.title ?? ""),
  };
}

// Only explicit user selections are remembered. Track IDs, titles and external
// file names belong to one file and must never be reused in another episode.
export function rememberTrack(s: PlaybackSnapshot, command: PlayerCommand, key = preferenceKeys(s.location)) {
  if (command.type !== "set_audio_track" && command.type !== "set_subtitle_track"
    && command.type !== "set_secondary_subtitle_track" && command.type !== "set_audio_delay" && command.type !== "set_subtitle_delay") return;
  if (!key) return;
  try {
    const root: Preferences = JSON.parse(localStorage.getItem(key.series) || "{}") ?? {};
    const saved = root.overrides?.[key.episode] ?? root;
    if (command.type === "set_audio_delay" || command.type === "set_subtitle_delay") {
      if (!Number.isFinite(command.seconds)) return;
      saved[command.type === "set_audio_delay" ? "audioDelay" : "subtitleDelay"] = command.seconds;
    } else if (command.type === "set_secondary_subtitle_track") {
      const track = s.tracks.find(t => t.kind === "subtitle" && t.id === command.id);
      const selected = track && choice(track);
      if (command.id != null && !selected) return;
      saved.secondary = command.id == null ? null : selected;
    } else {
      const kind = command.type === "set_audio_track" ? "audio" : "subtitle";
      const track = s.tracks.find((t) => t.kind === kind && t.id === command.id);
      const selected = track && choice(track);
      if (command.id != null && !selected) return;
      saved[kind] = command.id == null ? null : selected;
      if (kind === "subtitle" && (command.id == null || command.id === s.secondarySubtitleTrack)) saved.secondary = null;
      const location = profileKeyFor(s.location);
      if (saved === root && location && saved[kind] !== undefined) {
        // Keep the existing server profile schema. Dub hints stay on this device.
        const item = saved[kind];
        const synced = item && { language: item.language, role: item.role, forced: item.forced, sdh: item.sdh };
        void saveProfile([{kind, location, choice: synced}]).catch(() => {});
      }
      if (saved === root && kind === "audio") {
        root.byEpisode ??= {};
        root.byEpisode[key.episode] = saved.audio ?? null;
      }
    }
    localStorage.setItem(key.series, JSON.stringify(root));
  } catch { /* Playback is independent of WebView storage. */ }
}

// A default track that was actually played is useful on resume, but
// must not change the default language for the rest of the series.
export function rememberPlayedAudio(s: PlaybackSnapshot) {
  const key = preferenceKeys(s.location);
  if (!key) return;
  const audio = playingTracks(s).audio;
  if (!audio) return;
  try {
    const saved: Preferences = JSON.parse(localStorage.getItem(key.series) || "{}") ?? {};
    if (saved.overrides?.[key.episode] || saved.byEpisode?.[key.episode] !== undefined) return;
    saved.byEpisode ??= {};
    saved.byEpisode[key.episode] = audio;
    localStorage.setItem(key.series, JSON.stringify(saved));
  } catch { /* Playback is independent of WebView storage. */ }
}

// An empty exception means the viewer chose episode scope before editing.
// Only edited fields shadow the series. These must never be synced as defaults.
export function setEpisodeScope(key: TrackKey, enabled: boolean) {
  if (key.episode === "movie") return false;
  try {
    const saved: Preferences = JSON.parse(localStorage.getItem(key.series) || "{}") ?? {};
    saved.overrides ??= {};
    if (enabled) saved.overrides[key.episode] ??= {};
    else {
      delete saved.overrides[key.episode];
      if (saved.byEpisode) delete saved.byEpisode[key.episode];
    }
    localStorage.setItem(key.series, JSON.stringify(saved));
    return true;
  } catch { return false; }
}

export function preferences(location: string, key = preferenceKeys(location)): TrackPreferences & {
  specific?: Choice | null; override?: TrackPreferences; defaults?: TrackPreferences;
} {
  if (!key) return {};
  try {
    const saved: Preferences = JSON.parse(localStorage.getItem(key.series) || "{}") ?? {};
    const { overrides, byEpisode, ...defaults } = saved;
    const override = overrides?.[key.episode];
    return { ...defaults, ...override, defaults, override,
      specific: override?.audio !== undefined ? override.audio : byEpisode?.[key.episode] };
  } catch { return {}; }
}

export function restoreProfileTracks(entries: ProfileEntry[]) {
  for (const { value } of entries) {
    if (value.kind !== "audio" && value.kind !== "subtitle") continue;
    const key = preferenceKeys(value.location.includes("/series/") ? value.location + "/1/1" : value.location);
    if (!key) continue;
    try {
      const current: Preferences = JSON.parse(localStorage.getItem(key.series) || "{}") ?? {};
      const old = current[value.kind];
      current[value.kind] = value.kind === "audio" && old && value.choice
        && old.language === value.choice.language && old.role === value.choice.role
        ? { ...value.choice, dubbed: old.dubbed } : value.choice;
      localStorage.setItem(key.series, JSON.stringify(current));
    } catch { /* A WebView storage failure must not block other titles. */ }
  }
}

export function needsTrackCheck(location: string) {
  const { audio, specific, subtitle } = preferences(location);
  return !!(audio || specific || subtitle);
}

// Carry the last actual tracks across EOF, including automatic choices and
// offsets restored from an older checkpoint. Never copy a path or a track ID.
export function playingTracks(s: PlaybackSnapshot): TrackPreferences {
  const audio = s.tracks.find((t) => t.kind === "audio" && t.id === s.audioTrack);
  const text = s.tracks.find((t) => t.kind === "subtitle" && t.id === s.subtitleTrack);
  const second = s.tracks.find(t => t.kind === "subtitle" && t.id === s.secondarySubtitleTrack);
  return {
    audio: audio && choice(audio),
    subtitle: text ? choice(text) : s.subtitleTrack === null && s.tracks.some((t) => t.kind === "subtitle") ? null : undefined,
    secondary: second && choice(second),
    audioDelay: s.audioDelay,
    subtitleDelay: s.subtitleDelay,
  };
}

export function nextTracks(s: PlaybackSnapshot, key = preferenceKeys(s.location)): TrackPreferences {
  const actual = playingTracks(s);
  const { override, defaults } = preferences(s.location ?? "", key);
  if (!override) return actual;
  for (const field of ["audio", "subtitle", "secondary", "audioDelay", "subtitleDelay"] as const) {
    if (field in override) Object.assign(actual, { [field]: defaults?.[field] });
  }
  return actual;
}

export function preferredAudio(location: string, start: number, previousAudio?: string, carry?: TrackPreferences, key?: TrackKey) {
  const { audio, specific, override } = preferences(location, key);
  if (carry?.requestedAudio) return { language: carry.requestedAudio, role: "main" as const };
  if (override?.audio !== undefined) return override.audio;
  if (start > 0 && key && !location.startsWith("kinora-stream://")) return;
  if (start > 0 && specific !== undefined) return specific;
  if (carry?.audio !== undefined) return carry.audio;
  if (previousAudio && previousAudio !== audio?.language) return { language: previousAudio, role: "main" as const };
  return audio;
}

export function preferredSubtitle(saved: ReturnType<typeof preferences>, start: number, carry?: TrackPreferences) {
  if (saved.override?.subtitle !== undefined) return saved.override.subtitle;
  if (start > 0) return carry?.sameEpisode ? carry.subtitle : undefined;
  return carry?.subtitle === undefined ? saved.subtitle : carry.subtitle;
}

export function seriesTracks(s: PlaybackSnapshot, start: number, previousAudio?: string, carry?: TrackPreferences, key = preferenceKeys(s.location)): PlayerCommand[] {
  if (!s.location || (!carry && !key)) return [];
  const saved = preferences(s.location, key);
  const local = saved.override;
  const commands: PlayerCommand[] = [];
  const audio = preferredAudio(s.location, start, previousAudio, carry, key);
  if (typeof audio?.language === "string") {
    const track = matchingAudio(s, audio.language, audio.role, "dubbed" in audio ? audio.dubbed : undefined);
    if (track && track.id !== s.audioTrack) commands.push({ type: "set_audio_track", id: track.id });
  } else if (audio === null && s.audioTrack != null) {
    commands.push({ type: "set_audio_track", id: null });
  }
  // The native checkpoint knows the primary language and both delays.
  // The secondary language is always rematched against this file's tracks.
  let primary = s.subtitleTrack;
  if (start <= 0 || local || carry?.sameEpisode) {
    const audioDelay = local?.audioDelay ?? (start <= 0 ? carry?.audioDelay ?? saved.audioDelay : undefined);
    const subtitleDelay = local?.subtitleDelay ?? (start <= 0 ? carry?.subtitleDelay ?? saved.subtitleDelay : undefined);
    if (typeof audioDelay === "number" && Number.isFinite(audioDelay) && audioDelay !== s.audioDelay) {
      commands.push({ type: "set_audio_delay", seconds: audioDelay });
    }
    if (typeof subtitleDelay === "number" && Number.isFinite(subtitleDelay) && subtitleDelay !== s.subtitleDelay) {
      commands.push({ type: "set_subtitle_delay", seconds: subtitleDelay });
    }
    const wanted = preferredSubtitle(saved, start, carry);
    if (wanted !== undefined) {
      const id = matchSubtitle(s, wanted);
      const selected = s.tracks.some(t => t.kind === "subtitle" && t.id === primary);
      if (id !== primary && (!wanted || id != null || selected)) {
        commands.push({ type: "set_subtitle_track", id });
        primary = id;
      }
    }
  }
  const second = local?.secondary !== undefined || carry?.secondary === undefined ? saved.secondary : carry.secondary;
  if (second !== undefined && primary != null && !s.castDevice) {
    const id = matchSubtitle(s, second, primary);
    if (id !== (s.secondarySubtitleTrack ?? null)) commands.push({ type: "set_secondary_subtitle_track", id });
  }
  return commands;
}

export function matchSubtitle(s: PlaybackSnapshot, wanted: Choice | null, exclude?: number) {
  let best = -1;
  let id: number | null = null;
  if (wanted && typeof wanted.language === "string") {
    for (const track of s.tracks) {
      if (track.kind !== "subtitle" || track.id === exclude) continue;
      const candidate = choice(track);
      if (!candidate || candidate.forced !== !!wanted.forced
        || !compatibleTrackLanguage(candidate.language, wanted.language.toLowerCase())) continue;
      const score = (candidate.sdh === !!wanted.sdh ? 4 : 0)
        + (candidate.language === wanted.language.toLowerCase() ? 2 : 0) + (track.id === s.subtitleTrack ? 1 : 0);
      if (score > best) { id = track.id; best = score; }
    }
  }
  return id;
}
