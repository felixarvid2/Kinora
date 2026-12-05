// Types mirroring the Rust command interface (src-tauri/src/commands).
// Keep in sync with the serde representations there.

export type LibraryKind = "movies" | "tv" | "anime" | "music" | "home_videos" | "other";
export type Theme = "dark" | "light" | "system";
export type PosterSize = "small" | "medium" | "large";
export type HwDecode = "no" | "auto-safe" | "auto";
export type VideoSurfaceMode = "window" | "embedded";

export interface AppInfo {
  name: string;
  version: string;
  dataDir: string;
  schemaVersion: number;
  os: string;
  arch: string;
}

export interface AppSettings {
  interface: {
    theme: Theme;
    home_sections: string[];
    poster_size: PosterSize;
    reduce_motion: boolean;
  };
  playback: {
    hardware_decoding: HwDecode;
    video_surface: VideoSurfaceMode;
    default_volume: number;
    default_speed: number;
    resume_threshold_percent: number;
    watched_threshold_percent: number;
    audio_languages: string[];
    seek_step_seconds: number;
    audio_device: string;
  };
  library: {
    watch_folders: boolean;
    scan_on_startup: boolean;
    generate_thumbnails: boolean;
  };
  metadata: {
    online_lookup: boolean;
    language: string;
    tmdb_api_key: string | null;
    enabled_providers: string[];
  };
  subtitles: {
    languages: string[];
    auto_select: boolean;
    font_scale: number;
    font: string;
    color: string;
    border_color: string;
  };
}

export interface LibraryFolder {
  id: number;
  libraryId: number;
  path: string;
  lastScannedAt: number | null;
}

export interface Library {
  id: number;
  name: string;
  kind: LibraryKind;
  position: number;
  createdAt: number;
  folders: LibraryFolder[];
}

export type TrackKind = "video" | "audio" | "subtitle";

export interface Track {
  id: number;
  kind: TrackKind;
  title: string | null;
  language: string | null;
  codec: string | null;
  default: boolean;
  forced: boolean;
  external: boolean;
  selected: boolean;
  channels: number | null;
  width: number | null;
  height: number | null;
}

export interface Chapter {
  title: string | null;
  time: number;
}

export interface AudioDevice {
  name: string;
  description: string;
}

export interface PlaybackSnapshot {
  location: string | null;
  mediaTitle: string | null;
  idle: boolean;
  paused: boolean;
  buffering: boolean;
  cacheSeconds: number | null;
  position: number;
  duration: number | null;
  volume: number;
  muted: boolean;
  speed: number;
  tracks: Track[];
  audioTrack: number | null;
  subtitleTrack: number | null;
  videoTrack: number | null;
  subtitleDelay: number;
  audioDelay: number;
  chapters: Chapter[];
  chapter: number | null;
  abLoopA: number | null;
  abLoopB: number | null;
  fullscreen: boolean;
  onTop: boolean;
  hwdec: string | null;
  videoCodec: string | null;
  width: number | null;
  height: number | null;
  aspectOverride: string;
  audioDevice: string;
  audioDevices: AudioDevice[];
  hasVideo: boolean;
}

export interface OpenResult {
  location: string;
  start: number;
}

export interface VideoAdjustments {
  brightness: number;
  contrast: number;
  saturation: number;
  gamma: number;
  hue: number;
  deinterlace: boolean;
  rotate: number;
  flipHorizontal: boolean;
}

export type PlayerCommand =
  | { type: "play" }
  | { type: "pause" }
  | { type: "toggle_pause" }
  | { type: "stop" }
  | { type: "seek_to"; seconds: number }
  | { type: "seek_by"; seconds: number }
  | { type: "frame_step" }
  | { type: "frame_back_step" }
  | { type: "set_volume"; volume: number }
  | { type: "set_muted"; muted: boolean }
  | { type: "set_speed"; speed: number }
  | { type: "set_audio_track"; id: number | null }
  | { type: "set_subtitle_track"; id: number | null }
  | { type: "add_subtitle"; path: string }
  | { type: "set_subtitle_delay"; seconds: number }
  | { type: "set_audio_delay"; seconds: number }
  | { type: "set_chapter"; index: number }
  | { type: "step_chapter"; delta: number }
  | { type: "cycle_ab_loop" }
  | { type: "clear_ab_loop" }
  | { type: "set_aspect"; aspect: string }
  | { type: "set_audio_device"; name: string }
  | { type: "set_fullscreen"; fullscreen: boolean }
  | { type: "set_on_top"; onTop: boolean }
  | { type: "set_hwdec"; hwdec: HwDecode }
  | { type: "set_video_adjustments"; adjustments: VideoAdjustments };

export interface PlaybackPosition {
  location: string;
  fileId: number | null;
  positionMs: number;
  durationMs: number | null;
  audioTrack: number | null;
  subtitleTrack: number | null;
  subtitleDelayMs: number;
  audioDelayMs: number;
  updatedAt: number;
}

export interface HistoryEntry {
  id: number;
  location: string;
  title: string | null;
  fileId: number | null;
  itemId: number | null;
  startedAt: number;
  endedAt: number | null;
  positionMs: number | null;
  durationMs: number | null;
  completed: boolean;
}

/** Error shape returned by every command. */
export interface CommandError {
  kind: "not_found" | "invalid" | "playback" | "internal";
  message: string;
}
