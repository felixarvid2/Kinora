// Types mirroring the Rust command interface (src-tauri/src/commands).
// Keep in sync with the serde representations there.

export type LibraryKind = "movies" | "tv" | "anime" | "music" | "home_videos" | "other";
export type UiLanguage = "en" | "sv";
export type Theme = "dark" | "light" | "system";
export type PosterSize = "small" | "medium" | "large";
export type HwDecode = "no" | "auto-safe" | "auto";
export type VideoSurfaceMode = "window" | "embedded";

export interface CatalogueVersion {
  fileId: number;
  itemId: number;
  title: string;
  height: number | null;
  durationMs: number | null;
}

export type ProfileChoice = {language: string; role?: "main" | "description" | "commentary"; forced: boolean; sdh: boolean};
export type ProfileValue =
  | {kind: "queue"; location: string; rank: number | null}
  | {kind: "guide"; location: string; title: string; year: number | null; episodes: [number, number][]}
  | {kind: "audio" | "subtitle"; location: string; choice: ProfileChoice | null}
  | {kind: "languages"; audio: string[]; subtitles: string[]; autoSelect: boolean};
export type ProfileEntry = {revision: number; value: ProfileValue};

export interface StreamTitle {
  location: string;
  title: string;
  year: number | null;
  poster: string | null;
}

export interface StreamProgress {
  location: string;
  watched: boolean;
  positionMs: number;
  durationMs: number | null;
}

export interface StreamCatalogueEntry extends StreamTitle {
  episodes: [number, number][];
}

export interface StreamActivity {
  playback: (StreamProgress & { title: string | null })[];
  catalogue: StreamCatalogueEntry[];
}

export interface SavedStream extends StreamTitle {
  kind: "torrent" | "direct";
  quality: string;
  filename: string;
  source: string | null;
}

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
    home_order?: string[];
    poster_size: PosterSize;
    reduce_motion: boolean;
    separate_stream_tabs: boolean;
    hide_spoilers: boolean;
    tv_previews: boolean;
    tv_watch_next: boolean;
    language: UiLanguage;
  };
  playback: {
    hardware_decoding: HwDecode;
    video_surface: VideoSurfaceMode;
    default_volume: number;
    default_speed: number;
    autoplay_stream_episodes: boolean;
    auto_skip_intro: boolean;
    cast_receiver_id: string;
    tv_match_frame_rate: boolean;
    tv_match_hdr: boolean;
    tv_surround: boolean;
    audio_mode: "original" | "dialogue" | "night";
    preload_stream_episodes: boolean;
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
    /** Minutes between rescans of libraries on network shares; 0 = never. */
    network_rescan_minutes: number;
  };
  metadata: {
    online_lookup: boolean;
    language: string;
    tmdb_api_key: string | null;
    enabled_providers: string[];
  };
  subtitles: {
    providers: string[] | null;
    translation_endpoint: string;
    languages: string[];
    auto_select: boolean;
    font_scale: number;
    font: string;
    color: string;
    border_color: string;
    background_color: string;
    background_opacity: number;
    position: number;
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
  hearingImpaired?: boolean;
  visualImpaired?: boolean;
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

export interface ResumeReview {
  id: number;
  saved: number;
  previousDuration: number;
  duration: number;
  suggested: number;
  editionChanged?: boolean;
  chaptersChanged?: boolean;
}

export interface PlaybackSnapshot {
  checkingResume?: boolean;
  resumeReview?: ResumeReview;
  castDevice?: string;
  castServer?: string;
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
  secondarySubtitleTrack?: number | null;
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
  | { type: "resolve_resume"; id: number; seconds: number | null }
  | { type: "seek_to"; seconds: number }
  | { type: "seek_by"; seconds: number }
  | { type: "frame_step" }
  | { type: "frame_back_step" }
  | { type: "set_volume"; volume: number }
  | { type: "set_muted"; muted: boolean }
  | { type: "set_speed"; speed: number }
  | { type: "set_audio_track"; id: number | null }
  | { type: "set_subtitle_track"; id: number | null }
  | { type: "set_secondary_subtitle_track"; id: number | null }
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

/** A saved network location. The password is in the system keychain. */
export interface NetworkSource {
  id: number;
  name: string;
  kind: "smb" | "nfs" | "http" | "ftp" | "webdav" | "dlna";
  uri: string;
  username: string | null;
  createdAt: number;
}

export interface NetworkEntry {
  name: string;
  isDir: boolean;
  size: number;
  /** Seconds since the Unix epoch. */
  modified: number | null;
  /** smb:// address; play it with playerOpen. */
  location: string;
  playable: boolean;
}

export interface NetworkListing {
  source: NetworkSource;
  /** Path below the location's folder, "" at the top. */
  path: string;
  location: string;
  entries: NetworkEntry[];
}

/** A DLNA/UPnP media server found on the local network. */
export interface MediaServer {
  /** Device description URL; identifies the server. */
  location: string;
  name: string;
  udn: string;
  model: string | null;
}

export interface MediaServerEntry {
  /** Object id; browse a folder by it. */
  id: string;
  title: string;
  isDir: boolean;
  kind: "video" | "audio" | "image" | null;
  /** HTTP URL of the file (items only). */
  url: string | null;
  size: number | null;
  durationMs: number | null;
  childCount: number | null;
  playable: boolean;
}

export interface MediaServerListing {
  server: MediaServer;
  id: string;
  entries: MediaServerEntry[];
}

/** A Kinora server the app is signed in to (the token is in the keychain). */
export interface TvSession {
  delivery?: "remux" | "encode" | null;
  reconnecting?: boolean;
  encoder?: { busy: boolean; failed: boolean; firstMs: number | null };
  id: string;
  title: string;
  item: number | null;
  location: string | null;
  positionMs: number;
  durationMs: number;
  receiver: string;
  remaining: number;
  renew?: boolean;
  autoNext?: boolean;
  canStopAfter?: boolean;
  paused: boolean;
  buffering: boolean;
  volume: number;
  muted: boolean;
  phase: "starting" | "playing" | "needs_phone" | "failed" | "finished" | "stopped";
  revision?: number;
  tracks?: { id: number; audio: boolean; language: string; selected: boolean; hearingImpaired: boolean; forced: boolean }[];
  jumps?: { kind: "intro" | "credits"; start: number; end: number }[];
}

export interface RemoteServer {
  id: number;
  name: string;
  /** `http(s)://host[:port]` */
  url: string;
  username: string;
  createdAt: number;
  /** Largest picture height to stream (the server transcodes); `null`
   * plays the original file. */
  streamMaxHeight: number | null;
}

/** What a device signed in to a Kinora server is playing (for its
 * administrators). */
export interface NowPlaying {
  user: string;
  client: string | null;
  itemId: number;
  title: string;
  positionMs: number;
  durationMs: number | null;
  transcoding: boolean;
  secondsAgo: number;
}

/** A library on a Kinora server; folders are only shown to its admins. */
export interface RemoteLibrary {
  id: number;
  name: string;
  kind: LibraryKind;
  folders?: string[] | null;
}

/** An offline copy of a catalogue stream or Kinora server item. */
export interface Download {
  travel?: boolean;
  streamLocation?: string | null;
  streamKind?: "torrent" | "direct" | null;
  streamFilename?: string | null;
  id: number;
  serverId: number;
  itemId: number;
  title: string;
  subtitle: string | null;
  kind: ItemKind;
  /** Relative to the data directory. */
  poster: string | null;
  path: string;
  sizeBytes: number | null;
  receivedBytes: number;
  status: "queued" | "downloading" | "paused" | "done" | "failed";
  error: string | null;
  createdAt: number;
  completedAt: number | null;
  /** Height of a smaller copy; null for the original file. */
  maxHeight: number | null;
  /** 0..1 for smaller copies, whose size is not known in advance. */
  progress: number | null;
}

export interface RemoteListing {
  server: RemoteServer;
  /** The server's items; posters point at local copies. */
  items: ItemSummary[];
  /** How many match over all pages (first pages from newer servers only). */
  total: number | null;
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

// ---- Library browsing ----

export type ItemKind = "movie" | "show" | "season" | "episode" | "artist" | "album" | "track" | "video";
export type ItemSort = "title" | "added" | "year" | "rating" | "number" | "last_played";

export interface ItemSummary {
  id: number;
  libraryId: number;
  kind: ItemKind;
  title: string;
  year: number | null;
  /** Older servers may only supply this on the detail page. */
  releaseDate?: string | null;
  parentId: number | null;
  parentTitle: string | null;
  seasonNumber: number | null;
  episodeNumber: number | null;
  episodeNumberEnd: number | null;
  trackNumber: number | null;
  discNumber: number | null;
  runtimeMs: number | null;
  rating: number | null;
  overview: string | null;
  /** Relative to the data directory. */
  poster: string | null;
  backdrop: string | null;
  addedAt: number;
  watched: boolean;
  favorite: boolean;
  playCount: number;
  positionMs: number | null;
  childCount: number;
  unwatchedCount: number;
  height: number | null;
  missing: boolean;
}

export interface ItemQuery {
  libraryId?: number;
  /** Only items in these libraries. */
  libraryIds?: number[];
  kinds?: ItemKind[];
  parentId?: number;
  sort?: ItemSort;
  descending?: boolean;
  unwatchedOnly?: boolean;
  favoritesOnly?: boolean;
  genre?: string;
  minYear?: number;
  maxYear?: number;
  minHeight?: number;
  search?: string;
  includeSeries?: boolean;
  /** Only these items. */
  ids?: number[];
  /** Only items this person is credited on. */
  personId?: number;
  limit?: number;
  offset?: number;
  /** Continue after this item (the last of the page before it) instead of `offset`. */
  afterId?: number;
}

export interface SearchQuery {
  text: string;
  /** Only these kinds; every kind when empty. */
  kinds?: ItemKind[];
  /** The page size for each kind. */
  limit?: number;
  /** How many of each kind's matches the page before held. */
  offset?: number;
}

/** How many items of one kind match a search. */
export interface SearchCount {
  kind: ItemKind;
  total: number;
}

/** A page of global search results and the whole match's count per kind. */
export interface SearchResults {
  items: ItemSummary[];
  counts: SearchCount[];
}

export interface StreamRecord {
  streamIndex: number;
  kind: string;
  codec: string | null;
  profile: string | null;
  language: string | null;
  title: string | null;
  width: number | null;
  height: number | null;
  frameRate: number | null;
  hdr: string | null;
  channels: number | null;
  channelLayout: string | null;
  sampleRate: number | null;
  bitDepth: number | null;
  isDefault: boolean;
  isForced: boolean;
}

export interface FileDetail {
  id: number;
  path: string;
  sizeBytes: number;
  container: string | null;
  durationMs: number | null;
  bitrate: number | null;
  width: number | null;
  height: number | null;
  missing: boolean;
  /** The version the user chose to play. */
  preferred: boolean;
  streams: StreamRecord[];
  subtitles: { path: string; format: string; language: string | null; isForced: boolean }[];
}

export interface ItemDetail extends ItemSummary {
  originalTitle: string | null;
  tagline: string | null;
  releaseDate: string | null;
  contentRating: string | null;
  matchStatus: "unmatched" | "matched" | "manual" | "failed";
  lockedFields: string[];
  genres: string[];
  credits: { personId: number; name: string; role: string; character: string | null; photoPath: string | null }[];
  externalIds: { provider: string; externalId: string }[];
  ancestors: { id: number; kind: ItemKind; title: string }[];
  files: FileDetail[];
}

export interface ItemEdit {
  title?: string;
  originalTitle?: string;
  year?: number;
  overview?: string;
  tagline?: string;
  rating?: number;
  contentRating?: string;
  genres?: string[];
}

export interface HomeRows {
  continueWatching: ItemSummary[];
  nextUp: ItemSummary[];
  recentlyAddedMovies: ItemSummary[];
  recentlyAddedShows: ItemSummary[];
  recentlyAdded: ItemSummary[];
  recentlyWatched: ItemSummary[];
  favorites: ItemSummary[];
}

/** A link or folder a scan left out, and why. */
export interface SkippedPath {
  path: string;
  reason: string;
}

export interface ScanReport {
  libraryId: number;
  added: number;
  updated: number;
  unchanged: number;
  missing: number;
  restored: number;
  thumbnails: number;
  /** Images found next to the media. */
  localArtwork: number;
  /** NFO files whose metadata was applied in this scan. */
  nfoFiles: number;
  removedItems: number;
  errors: [string, string][];
  /** Links and folders the walk left out, with the reason. */
  skipped: SkippedPath[];
  cancelled: boolean;
  durationMs: number;
}

export type ScanEvent =
  | { type: "started"; libraryId: number }
  | { type: "progress"; libraryId: number; done: number; total: number; current: string }
  | { type: "finished"; report: ScanReport }
  | { type: "failed"; libraryId: number; message: string };

export type LookupKind = "movie" | "show" | "album" | "artist";

/** A provider search result (fix match). */
export type PickableArt = "poster" | "backdrop" | "cover";

/** An image a provider offers for an item. */
export interface ImageCandidate {
  provider: string;
  kind: PickableArt;
  url: string;
  preview: string;
  width: number | null;
  height: number | null;
  language: string | null;
}

export interface ArtworkChoices {
  candidates: ImageCandidate[];
  /** What is shown now, per kind: `user`, `local`, `generated` or a provider. */
  selected: { kind: PickableArt; source: string; remoteUrl: string | null }[];
}

export interface Candidate {
  provider: string;
  id: string;
  kind: LookupKind;
  title: string;
  year: number | null;
  overview: string | null;
  imageUrl: string | null;
  /** Artist credit for albums, disambiguation for artists. */
  subtitle: string | null;
  providerScore: number | null;
  /** Where a show is from (`US`), when the provider says. */
  country?: string;
}

export type MatchOutcome =
  | { type: "matched"; provider: string; id: string; title: string }
  | { type: "no_match" }
  | { type: "skipped"; reason: string };

export interface MatchReport {
  libraryId: number;
  matched: number;
  noMatch: number;
  skipped: number;
  errors: [string, string][];
  cancelled: boolean;
  /** Set when the run stopped early (offline, key rejected). */
  stopped: string | null;
}

export type MetadataEvent =
  | { type: "progress"; libraryId: number; done: number; total: number; current: string }
  | { type: "finished"; libraryId: number; report: MatchReport }
  | { type: "failed"; libraryId: number; message: string };

export type RepeatMode = "off" | "all" | "one";

export interface QueueEntry {
  itemId: number | null;
  showId?: number;
  location: string;
  title: string;
  subtitle: string | null;
  kind: string | null;
  durationMs: number | null;
}

export interface QueueView {
  entries: QueueEntry[];
  current: number | null;
  repeat: RepeatMode;
  stopAfterCurrent?: boolean;
  hasNext: boolean;
  hasPrevious: boolean;
}

export type QueueCommand =
  | { type: "next" }
  | { type: "previous" }
  | { type: "jump"; index: number }
  | { type: "remove"; index: number }
  | { type: "move"; from: number; to: number }
  | { type: "clear_upcoming" }
  | { type: "stop_after_current"; location: string }
  | { type: "shuffle" }
  | { type: "set_repeat"; mode: RepeatMode };

// ---- Collections and playlists ----

export interface CollectionSummary {
  id: number;
  name: string;
  description: string | null;
  kind: "manual" | "smart" | "provider";
  /** Where a provider collection (a film series) came from: `tmdb` or `nfo`. */
  provider: string | null;
  /** The filter of a smart collection. */
  filter: ItemQuery | null;
  itemCount: number;
  /** Up to four posters for the tile (relative to the data directory). */
  posters: string[];
  updatedAt: number;
}

export interface CollectionView {
  collection: CollectionSummary;
  items: ItemSummary[];
}

export interface PlaylistSummary {
  id: number;
  name: string;
  kind: "standard" | "smart";
  rules: ItemQuery | null;
  entryCount: number;
  durationMs: number;
  updatedAt: number;
}

/** `import_playlist`: the new playlist, and what the import left out. */
export interface PlaylistImport extends PlaylistSummary {
  skipped: number;
  truncated: boolean;
}

export interface PlaylistEntry {
  /** Null for the computed entries of smart playlists. */
  id: number | null;
  position: number;
  item: ItemSummary | null;
  location: string | null;
  title: string;
}

export interface PlaylistView {
  playlist: PlaylistSummary;
  entries: PlaylistEntry[];
}

export interface NamedRef {
  id: number;
  name: string;
}

// ---- People ----

export interface PersonDetail {
  id: number;
  name: string;
  photoPath: string | null;
  provider: string | null;
  externalId: string | null;
  /** Newest first. Roles of one item are joined, e.g. "director, writer". */
  credits: { item: ItemSummary; role: string; character: string | null }[];
}

/** A plugin's manifest (`kinora-plugin.toml`). */
export interface PluginManifest {
  id: string;
  name: string;
  version: string;
  description: string;
  author: string;
  api: string;
  kind: PluginKind;
  component: string;
  permissions: { network: string[] };
}

export type PluginKind = "metadata-provider" | "subtitle-provider" | "item-actions" | "stream-provider";

/** The stream plugin that comes with the app, installed or not. */
export interface BundledPlugin {
  manifest: PluginManifest;
  /** What installing it allows, e.g. `network:*`. */
  requested: string[];
  installed: PluginView | null;
  /** The app has a newer version than the one installed. */
  newer: boolean;
}

/** A running stream-provider plugin. */
export interface StreamPluginInfo {
  id: string;
  name: string;
  version: string;
  description: string;
}

export interface StreamPluginPage {
  status: number;
  url: string;
  contentType: string | null;
  body: string;
}

export type DebridProvider = "off" | "stremthru" | "dmm";

export interface DebridTorrent {
  id: string;
  filename: string;
  status: string;
  progress: number;
}

export interface DebridInfo {
  status: string;
  progress: number;
  files: { id: number; path: string; bytes: number; selected: number }[];
}

export interface StreamTorrentRequest {
  source: string;
  filename?: string;
  season?: number;
  episode?: number;
}

export interface StremioAddon {
  id: string;
  name: string;
  host: string;
  types: string[];
  torrentio: boolean;
}

export interface StremioSource {
  audioLanguages?: string[];
  subtitleLanguages?: string[];
  key: string;
  name: string;
  title: string;
  filename: string;
  size: number | null;
  hash: string | null;
  fileIdx: number | null;
  cached: boolean;
}

export type StremioReplay = {
  kind: "stremio"; addon: string; video: string; key: string; filename: string; cached: boolean;
};

export type StreamReplay =
  | StremioReplay
  | { kind: "torrent"; hash: string; filename: string }
  | { kind: "direct"; url: string }
  | { kind: "debrid"; id: string; fileId: number; filename: string };

export interface SegmentTime { start_ms: number; end_ms: number }
export interface StreamSegments {
  intro: SegmentTime | null;
  outro: SegmentTime | null;
  post_credits: SegmentTime | null;
  no_intro?: boolean;
  no_outro?: boolean;
}

export interface StreamTorrentStream {
  infoHash?: string | null;
  url: string;
  filename: string;
  size: number;
}

export interface StreamSubtitleObject {
  id: string;
  url: string;
  lang: string;
  label?: string;
}

/** What is playing, as a subtitle plugin search. */
export interface SubtitleQuery {
  title: string;
  year: number | null;
  season: number | null;
  episode: number | null;
  languages: string[];
  fileName: string | null;
}

/** The native player also guards the session and selected tracks. */
export interface SubtitleSelection {
  location: string;
  secondary: boolean;
}

/** An action an item action plugin offers for an item. */
export interface PluginAction {
  plugin: string;
  pluginName: string;
  id: string;
  label: string;
}

/** What a plugin action came to; a link is opened only once the user agrees. */
export type ActionOutcome = { type: "message"; value: string } | { type: "openUrl"; value: string };

export interface PluginSubtitle {
  plugin: string;
  pluginName: string;
  id: string;
  language: string;
  name: string;
  format: "srt" | "vtt" | "ass";
  hearingImpaired: boolean;
}

/** A plugin folder about to be installed. */
export interface PluginOffer {
  path: string;
  manifest: PluginManifest;
  requested: string[];
  installedVersion: string | null;
}

export interface PluginView {
  id: string;
  name: string;
  version: string;
  description: string;
  author: string;
  kind: PluginKind;
  enabled: boolean;
  requested: string[];
  granted: string[];
  status: "running" | "disabled" | "failed";
  error: string | null;
}

export interface RestoreStatus {
  /** A backup replaces the library at the next start. */
  pending: boolean;
  /** Set when a backup was restored at this start: where the previous library was kept. */
  previousKeptAt: string | null;
}

/** A folder on the phone, for the file picker (Android). */
export interface DeviceFolder {
  /** Null for the list of storage volumes. */
  path: string | null;
  name: string;
  parent: string | null;
  /** Nothing is above it. */
  top: boolean;
  entries: { name: string; path: string; isDir: boolean; size: number | null }[];
}
