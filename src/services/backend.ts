// Typed access to the Rust backend. Every call goes through `call`, so the
// app can also run in a plain browser against the in-memory mock (for UI
// development and tests) without code changes elsewhere.

import { convertFileSrc, invoke, isTauri } from "@tauri-apps/api/core";
import type { WatchRequest, WatchReplies } from "./watchHistory";
import { emit, listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  BundledPlugin,
  ArtworkChoices,
  PickableArt,
  AppInfo,
  AppSettings,
  Candidate,
  CollectionSummary,
  CollectionView,
  CommandError,
  HistoryEntry,
  HomeRows,
  ItemDetail,
  ItemEdit,
  ItemQuery,
  ItemSummary,
  Library,
  LibraryFolder,
  LibraryKind,
  MatchOutcome,
  NamedRef,
  MediaServer,
  MediaServerListing,
  NetworkListing,
  NetworkSource,
  OpenResult,
  DebridProvider,
  DebridTorrent,
  DebridInfo,
  PlaybackPosition,
  PlaybackSnapshot,
  PlayerCommand,
  PersonDetail,
  PlaylistImport,
  PlaylistSummary,
  PlaylistView,
  QueueCommand,
  QueueView,
  Download,
  SavedStream,
  StreamTitle,
  StreamActivity,
  StreamCatalogueEntry,
  StreamProgress,
  DeviceFolder,
  RemoteLibrary,
  RemoteListing,
  SubtitleQuery,
  SubtitleSelection,
  PluginSubtitle,
  PluginAction,
  ActionOutcome,
  RemoteServer,
  NowPlaying,
  PluginOffer,
  RestoreStatus,
  PluginView,
  SearchQuery,
  SearchResults,
  StreamPluginInfo,
  StreamPluginPage,
  StreamTorrentRequest,
  StreamTorrentStream,
  StreamReplay,
  StremioAddon, StremioSource, StremioReplay,
  StreamSegments,
} from "@/types/api";
import { beginHealth } from "./playbackHealth";
import { isAndroid } from "@/lib/device";
import { t } from "@/i18n";
import { pickOnDevice } from "@/stores/devicePicker";
// Keep the browser demo and its sample libraries out of the native startup path.
let preview: typeof import("./mock") | undefined;
let loadingPreview: Promise<typeof import("./mock")> | undefined;
function loadPreview() {
  // Home, the shared player and the settings store start together.
  return loadingPreview ??= import("./mock")
    .then(module => preview = module)
    .finally(() => { loadingPreview = undefined; });
}

export type UpdateResult =
  | { status: "ready"; version: string; path?: string }
  | { status: "manual"; path: string }
  | { status: "current" | "unofficial" | "permission" | "opened" };

export const inTauri = (): boolean => isTauri();

/** Runs a stream plugin's script with its `host` and gives what it defines. */
export type StreamPluginFactory = (host: unknown) => unknown;

/**
 * Load a stream plugin's script from the app (`serve_script` in plugins.rs).
 * As a script element, since the content security policy forbids evaluating
 * strings as code.
 */
async function loadPluginScript(id: string, version: string): Promise<StreamPluginFactory> {
  const scope = window as { __kinoraStreamPlugins?: Record<string, StreamPluginFactory> };
  const element = document.createElement("script");
  element.src = `${convertFileSrc(id, "kinora-plugin")}?${encodeURIComponent(version)}`;
  try {
    await new Promise<void>((resolve, reject) => {
      element.onload = () => resolve();
      element.onerror = () => reject(new Error("the app did not give it to the page"));
      document.head.append(element);
    });
  } finally {
    element.remove();
  }
  const factory = scope.__kinoraStreamPlugins?.[id];
  if (!factory) throw new Error("it is not valid JavaScript");
  delete scope.__kinoraStreamPlugins![id];
  return factory;
}

// Catalogue opens and Cast have their own earlier Play boundary.
const localOpens = new Set(["player_open", "play_item", "play_items", "play_version",
  "play_download", "play_remote", "play_playlist", "play_locations", "play_catalogue_version"]);

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  const health = localOpens.has(command) ? beginHealth("local") : undefined;
  try {
    return inTauri() ? await invoke<T>(command, args) : await (preview ?? await loadPreview()).mockCall<T>(command, args);
  } catch (e) {
    const error = toError(e);
    health?.fail(error);
    throw error;
  }
}

/** Normalise whatever a command threw into an `Error` with a readable message. */
export function toError(e: unknown): Error {
  if (e instanceof Error) return e;
  if (typeof e === "object" && e !== null && "message" in e) {
    const ce = e as CommandError;
    const err = new Error(ce.message === "wrong_episode"
      ? t("This file is for a different episode. Choose another source.") : ce.message);
    err.name = ce.kind ?? "error";
    return err;
  }
  return new Error(String(e));
}

/** Subscribe to a backend event; returns an unsubscribe function. */
export async function on<T>(event: string, handler: (payload: T) => void): Promise<UnlistenFn> {
  if (inTauri()) return listen<T>(event, (e) => handler(e.payload));
  return (preview ?? await loadPreview()).mockListen(event, handler as (p: unknown) => void);
}

export const PLAYER_STATE_EVENT = "player://state";
export const PLAYER_ENDED_EVENT = "player://ended";
export const PLAYER_ERROR_EVENT = "player://error";
export const SCAN_EVENT = "library://scan";
export const LIBRARY_CHANGED_EVENT = "library://changed";
export const METADATA_EVENT = "library://metadata";
export const QUEUE_EVENT = "player://queue";
/** Another app gave Kinora something to play, and it does. */
export const OPENED_EVENT = "device://opened";

let debridRequest = 0;
let preloadRequest = 0;
let subtitleRequest = 0;

// Keep preparation and playback under one cancellation listener. Only a
// new magnet needs preparation. A replay already names the exact cloud file.
async function playDebrid(
  target: { torrent: StreamTorrentRequest; existingOnly?: boolean } | { id: string; fileId: number },
  location: string, title: string, previous?: string, signal?: AbortSignal, startPaused?: boolean,
) {
  signal?.throwIfAborted();
  const requestId = ++debridRequest;
  const cancel = () => { if (inTauri()) void emit(`debrid-cancel-${requestId}`).catch(() => {}); };
  signal?.addEventListener("abort", cancel, { once: true });
  try {
    return await call<OpenResult & { filename: string; size: number }>("debrid_play", {
      request: { requestId, ...target, location, title, previous, startPaused },
    });
  } finally {
    signal?.removeEventListener("abort", cancel);
  }
}

export const backend = {
  watchAccounts: <T extends WatchRequest>(command: T) =>
    call<WatchReplies[T["action"]]>("watch_accounts", { command }),
  appUpdate: (action: "auto" | "check" | "install", version?: string) =>
    call<UpdateResult>("app_update", { action, version: version ?? null }),
  appInfo: () => call<AppInfo>("app_info"),
  backupDatabase: (destination?: string) => call<string>("backup_database", { destination }),
  restoreStatus: () => call<RestoreStatus>("restore_status"),
  restoreDatabase: (path: string) => call<number>("restore_database", { path }),
  cancelRestore: () => call<boolean>("cancel_restore"),
  restartApp: () => call<void>("restart_app"),
  exportDiagnostics: (destination: string, report: ReturnType<typeof import("./startupTimes").diagnosticSnapshot>) =>
    call<void>("export_diagnostics", { destination, report }),
  exportHistory: (destination: string) => call<number>("export_history", { destination }),

  getSettings: () => call<AppSettings>("get_settings"),
  saveSettings: (settings: AppSettings) => call<AppSettings>("save_settings", { settings }),

  listLibraries: () => call<Library[]>("list_libraries"),
  createLibrary: (name: string, kind: LibraryKind) => call<Library>("create_library", { name, kind }),
  renameLibrary: (id: number, name: string) => call<void>("rename_library", { id, name }),
  deleteLibrary: (id: number) => call<void>("delete_library", { id }),
  addLibraryFolder: (libraryId: number, path: string) =>
    call<LibraryFolder>("add_library_folder", { libraryId, path }),
  removeLibraryFolder: (folderId: number) => call<void>("remove_library_folder", { folderId }),

  catalogueVersions: (location: string) => call<import("@/types/api").CatalogueVersion[]>("catalogue_versions", { location }),
  playCatalogueVersion: (location: string, fileId: number, title: string, startPaused?: boolean) =>
    call<OpenResult>("play_catalogue_version", { location, fileId, title, startPaused }),
  profileEntries: () => call<import("@/types/api").ProfileEntry[]>("profile_entries"),
  saveProfileValues: (values: import("@/types/api").ProfileValue[]) => call<void>("save_profile_values", { values }),
  streamActivity: () => call<StreamActivity>("stream_activity"),
  rememberStreamCatalogue: (entry: StreamCatalogueEntry) => call<void>("remember_stream_catalogue", { entry }),
  streamTitles: (location?: string) => call<StreamTitle[]>("stream_titles", { location }),
  setStreamTitle: (item: StreamTitle, saved: boolean) => call<void>("set_stream_title", { item, saved }),
  nextForShow: (id: number) => call<ItemSummary | null>("next_for_show", { id }),
  setStreamWatched: (location: string, episodes: [number, number][], watched: boolean) =>
    call<void>("set_stream_watched", { location, episodes, watched }),
  downloadSpace: () => call<number | null>("download_space"),
  preloadWifi: () => call<boolean>("preload_wifi"),
  streamProgress: (location: string) => call<StreamProgress[]>("stream_progress", { location }),
  savedStreams: (location?: string) => call<SavedStream[]>("saved_streams", { location }),
  saveStream: (stream: SavedStream) => call<void>("save_stream", { stream }),
  removeSavedStream: (location: string) => call<void>("remove_saved_stream", { location }),
  listItems: (query: ItemQuery) => call<ItemSummary[]>("list_items", { query }),
  subtitleQuery: () => call<SubtitleQuery>("subtitle_query"),
  subtitleTool: async (target: SubtitleSelection, primary: number,
    action: { type: "sync"; audio: number } | { type: "translate"; address: string },
    signal: AbortSignal, progress: (percent: number) => void) => {
    signal.throwIfAborted();
    const requestId = ++subtitleRequest;
    const cancel = () => { if (inTauri()) void emit("subtitle-cancel-" + requestId).catch(() => {}); };
    const unsubscribe = await on<number>("subtitle-progress-" + requestId, progress);
    try {
      signal.throwIfAborted();
      signal.addEventListener("abort", cancel, { once: true });
      return await call<number | null>("subtitle_tool", { requestId, target, primary, action });
    } finally {
      signal.removeEventListener("abort", cancel);
      unsubscribe();
    }
  },
  searchPluginSubtitles: (plugin: string, query: SubtitleQuery) => call<PluginSubtitle[]>("search_plugin_subtitles", { plugin, query }),
  loadPluginSubtitle: (plugin: string, id: string, target: SubtitleSelection) => call<string>("load_plugin_subtitle", { plugin, id, target }),
  pluginItemActions: (itemId: number) => call<PluginAction[]>("plugin_item_actions", { itemId }),
  runPluginItemAction: (plugin: string, id: string, itemId: number) => call<ActionOutcome>("run_plugin_item_action", { plugin, id, itemId }),
  openPluginLink: (url: string) => call<void>("open_plugin_link", { url }),
  countItems: (query: ItemQuery) => call<number>("count_items", { query }),
  search: (text: string, perKind?: number) => call<ItemSummary[]>("search", { text, perKind }),
  /** A page per kind, with how many items of each match in all. */
  searchPage: (query: SearchQuery) => call<SearchResults>("search_page", { query }),
  person: (id: number) => call<PersonDetail>("person", { id }),
  itemDetail: (id: number) => call<ItemDetail>("item_detail", { id }),
  homeRows: () => call<HomeRows>("home_rows"),
  playItem: (id: number, resume = true, startPaused?: boolean) => call<OpenResult>("play_item", { id, resume, startPaused }),
  playVersion: (id: number, fileId: number, resume = true) => call<OpenResult>("play_version", { id, fileId, resume }),
  setPreferredFile: (id: number, fileId: number | null) => call<void>("set_preferred_file", { id, fileId }),
  playItems: (ids: number[], start = 0) => call<OpenResult>("play_items", { ids, start }),
  /** Play addresses in order; `titles` (same order) are shown instead of the file names. */
  streamReplay: (location: string) => call<StreamReplay | null>("stream_replay", { location }),
  checkPlaySource: (source: string) => call<void>("check_play_source", { source }),
  streamSegments: (imdb: string, episode?: [number, number]) =>
    call<StreamSegments | null>("stream_segments", { imdb, episode }),
  playStream: (location: string, source: string, title: string, previous?: string, replay?: StreamReplay, startPaused?: boolean) =>
    call<OpenResult>("play_stream", { location, source, title, previous, replay, startPaused }),
  playLocations: (locations: string[], start = 0, titles?: string[]) => call<OpenResult>("play_locations", { locations, start, titles }),
  queueState: () => call<QueueView>("queue_state"),
  queueAdd: (ids: number[], next: boolean) => call<number>("queue_add", { ids, next }),
  queue: (command: QueueCommand) => call<QueueView>("queue_command", { command }),
  setWatched: (id: number, watched: boolean) => call<void>("set_watched", { id, watched }),
  setFavorite: (id: number, favorite: boolean) => call<void>("set_favorite", { id, favorite }),
  editItem: (id: number, edit: ItemEdit) => call<ItemDetail>("edit_item", { id, edit }),
  genres: (libraryId?: number) => call<string[]>("genres", { libraryId }),
  scanLibrary: (id: number) => call<boolean>("scan_library", { id }),
  cancelScan: (id: number) => call<boolean>("cancel_scan", { id }),
  runningScans: () => call<number[]>("running_scans"),
  matchLibrary: (id: number, retry = false) => call<boolean>("match_library", { id, retry }),
  cancelMatching: (id: number) => call<boolean>("cancel_matching", { id }),
  runningMatches: () => call<number[]>("running_matches"),
  searchMetadata: (itemId: number, query?: string, year?: number) =>
    call<Candidate[]>("search_metadata", { itemId, query, year }),
  applyMatch: (itemId: number, provider: string, providerId: string) =>
    call<ItemDetail>("apply_match", { itemId, provider, providerId }),
  refreshItemMetadata: (itemId: number) => call<MatchOutcome>("refresh_item_metadata", { itemId }),
  mergeItems: (target: number, source: number) => call<ItemDetail>("merge_items", { target, source }),
  splitFile: (id: number, fileId: number) => call<ItemDetail>("split_file", { id, fileId }),
  moveEpisode: (id: number, showId: number, season: number, episode: number) =>
    call<ItemDetail>("move_episode", { id, showId, season, episode }),
  artworkChoices: (itemId: number) => call<ArtworkChoices>("artwork_choices", { itemId }),
  chooseArtwork: (itemId: number, kind: PickableArt, url: string) => call<ItemDetail>("choose_artwork", { itemId, kind, url }),
  artworkFromFile: (itemId: number, kind: PickableArt, path: string) => call<ItemDetail>("artwork_from_file", { itemId, kind, path }),
  resetArtwork: (itemId: number, kind: PickableArt) => call<ItemDetail>("reset_artwork", { itemId, kind }),

  listCollections: () => call<CollectionSummary[]>("list_collections"),
  collection: (id: number) => call<CollectionView>("collection", { id }),
  createCollection: (name: string, description?: string | null, filter?: ItemQuery | null) =>
    call<CollectionSummary>("create_collection", { name, description, filter }),
  updateCollection: (id: number, name?: string, description?: string | null, filter?: ItemQuery | null) =>
    call<CollectionSummary>("update_collection", { id, name, description, filter }),
  deleteCollection: (id: number) => call<void>("delete_collection", { id }),
  addToCollection: (id: number, itemIds: number[]) => call<number>("add_to_collection", { id, itemIds }),
  removeFromCollection: (id: number, itemId: number) => call<void>("remove_from_collection", { id, itemId }),
  collectionsOfItem: (itemId: number) => call<NamedRef[]>("collections_of_item", { itemId }),
  listPlaylists: () => call<PlaylistSummary[]>("list_playlists"),
  playlist: (id: number) => call<PlaylistView>("playlist", { id }),
  createPlaylist: (name: string, rules?: ItemQuery | null) => call<PlaylistSummary>("create_playlist", { name, rules }),
  updatePlaylist: (id: number, name?: string, rules?: ItemQuery | null) =>
    call<PlaylistSummary>("update_playlist", { id, name, rules }),
  deletePlaylist: (id: number) => call<void>("delete_playlist", { id }),
  addToPlaylist: (id: number, itemIds: number[]) => call<number>("add_to_playlist", { id, itemIds }),
  addLocationsToPlaylist: (id: number, entries: { location: string; title?: string | null }[]) =>
    call<number>("add_locations_to_playlist", { id, entries }),
  removePlaylistEntry: (id: number, entryId: number) => call<void>("remove_playlist_entry", { id, entryId }),
  movePlaylistEntry: (id: number, entryId: number, to: number) => call<void>("move_playlist_entry", { id, entryId, to }),
  playPlaylist: (id: number, start = 0) => call<OpenResult>("play_playlist", { id, start }),
  exportPlaylist: (id: number, path: string) => call<number>("export_playlist", { id, path }),
  importPlaylist: (path: string) => call<PlaylistImport>("import_playlist", { path }),

  networkSources: () => call<NetworkSource[]>("network_sources"),
  testNetworkSource: (uri: string, username: string | null, password: string | null) =>
    call<number>("test_network_source", { uri, username, password }),
  addNetworkSource: (name: string, uri: string, username: string | null, password: string | null) =>
    call<NetworkSource>("add_network_source", { name, uri, username, password }),
  renameNetworkSource: (id: number, name: string) => call<void>("rename_network_source", { id, name }),
  removeNetworkSource: (id: number) => call<void>("remove_network_source", { id }),
  browseNetwork: (id: number, path = "") => call<NetworkListing>("browse_network", { id, path }),
  /** DLNA servers on the local network; searches the first time and when `refresh`. */
  mediaServers: (refresh = false) => call<MediaServer[]>("media_servers", { refresh }),
  browseMediaServer: (location: string, id = "0") => call<MediaServerListing>("browse_media_server", { location, id }),
  /** Kinora servers this app is signed in to. */
  wifiDownloads: (enabled?:boolean) => call<boolean>("wifi_downloads",{enabled}),
  profiles: () => call<{id:string;name:string;hasPin?:boolean}[]>("local_profiles"),
  unlockProfile: (pin:string) => call<void>("unlock_profile",{pin}),
  changeProfilePin: (current:string,newPin:string|null) => call<void>("change_profile_pin",{current,newPin}),
  switchProfile: (id:string|null,name:string) => call<void>("switch_profile",{id,name}),
  pairServer: (address:string,name:string,code:string) => call<RemoteServer>("paired_login",{address,name,code}),
  serverDevices: (id:number) => call<[number,string,number][]>("device_action",{id,action:"list"}),
  deviceInvite: (id:number) => call<{code:string}>("device_action",{id,action:"invite"}),
  cancelInvite: (id:number) => call<void>("device_action",{id,action:"cancel"}),
  revokeDevice: (id:number,device:number) => call<void>("device_action",{id,action:"revoke",device}),
  catalogueChanges: (id: number, revision: number) =>
    call<number>("device_action", { id, action: "changes", device: revision }),
  syncProfile: (id:number, decision?: import("./catalogueSync").Decision) =>
    call<import("./catalogueSync").SyncResult>("device_action",{id,action:"profile",decision}),
  syncCatalogue: (id:number, decision?: import("./catalogueSync").Decision) =>
    call<import("./catalogueSync").SyncResult>("device_action",{id,action:"sync",decision}),
  screenExchange: (server: RemoteServer, request: import("./screenTransfer").Request) =>
    call<import("./screenTransfer").Reply>("screen_exchange", { id: server.id, createdAt: server.createdAt, request }),
  screenStage: (location: string, action: "prepare" | "frame" | "inspect" | "check" | "hold" | "accept" | "discard" | "complete" | "release", transfer = "", seconds?: number) =>
    call<number>("screen_stage", { location, action, transfer, seconds }),
  tvFormats: () => call<Record<string, number | boolean> | null>("tv_formats"),
  remoteServers: () => call<RemoteServer[]>("remote_servers"),
  addRemoteServer: (name: string, address: string, username: string, password: string) =>
    call<RemoteServer>("add_remote_server", { name, address, username, password }),
  signInRemoteServer: (id: number, password: string) => call<RemoteServer>("sign_in_remote_server", { id, password }),
  removeRemoteServer: (id: number) => call<void>("remove_remote_server", { id }),
  remoteNowPlaying: (id: number) => call<NowPlaying[] | null>("remote_now_playing", { id }),
  inspectPlugin: (path: string) => call<PluginOffer>("inspect_plugin", { path }),
  installPlugin: (path: string, id: string, granted: string[]) =>
    call<PluginView>("install_plugin", { path, id, granted }),
  listPlugins: () => call<PluginView[]>("list_plugins"),
  setPluginEnabled: (id: string, enabled: boolean) => call<PluginView>("set_plugin_enabled", { id, enabled }),
  removePlugin: (id: string) => call<void>("remove_plugin", { id }),
  bundledPlugin: () => call<BundledPlugin>("bundled_plugin"),
  installBundledPlugin: () => call<PluginView>("install_bundled_plugin"),
  debridTokenPage: () => call<void>("debrid_token_page"),
  stremioList: () => call<StremioAddon[]>("stremio_list"),
  stremioInstall: (manifest: string | null) =>
    call<StremioAddon[]>("stremio_install", { manifest, torrentio: manifest === null }),
  stremioRemove: (id: string) => call<StremioAddon[]>("stremio_remove", { id }),
  stremioStreams: async (id: string, video: string, refresh = false, signal?: AbortSignal) => {
    signal?.throwIfAborted();
    const requestId = ++debridRequest;
    const cancel = () => { if (inTauri()) void emit(`stremio-lookup-cancel-${requestId}`).catch(() => {}); };
    signal?.addEventListener("abort", cancel, { once: true });
    try {
      return await call<StremioSource[]>("stremio_streams", { id, video, refresh, requestId });
    } finally { signal?.removeEventListener("abort", cancel); }
  },
  stremioPlay: async (replay: StremioReplay, location: string, title: string, previous: string | undefined, signal: AbortSignal, startPaused?: boolean) => {
    signal.throwIfAborted();
    const requestId = ++debridRequest;
    const cancel = () => { if (inTauri()) void emit(`stremio-cancel-${requestId}`).catch(() => {}); };
    signal.addEventListener("abort", cancel, { once: true });
    try {
      return await call<OpenResult>("stremio_play", { request: { requestId, replay, location, title, previous, startPaused } });
    } finally {
      signal.removeEventListener("abort", cancel);
    }
  },

  debridConnected: () => call<boolean>("debrid_connected"),
  debridProvider: () => call<DebridProvider>("debrid_provider"),
  debridConfigure: (enabled: boolean, dmmKey?: string) => call<void>("debrid_configure", { enabled, dmmKey }),
  debridCached: async (provider: Exclude<DebridProvider, "off">, hashes: string[], signal?: AbortSignal) => {
    signal?.throwIfAborted();
    const requestId = ++debridRequest;
    const cancel = () => { if (inTauri()) void emit(`debrid-cancel-${requestId}`).catch(() => {}); };
    signal?.addEventListener("abort", cancel, { once: true });
    try {
      return await call<string[]>("debrid_cached", { requestId, provider, hashes });
    } finally { signal?.removeEventListener("abort", cancel); }
  },
  debridConnect: (token: string) => call<void>("debrid_connect", { token }),
  debridDisconnect: () => call<void>("debrid_disconnect"),
  debridTorrents: (page: number) => call<DebridTorrent[]>("debrid_torrents", { page }),
  debridInfo: (id: string) => call<DebridInfo>("debrid_info", { id }),
  debridSelect: (id: string, fileId: number) => call<void>("debrid_select", { id, fileId }),
  debridPlayTorrent: (torrent: StreamTorrentRequest, location: string, title: string, previous?: string, signal?: AbortSignal, startPaused?: boolean) =>
    playDebrid({ torrent }, location, title, previous, signal, startPaused),
  debridPlayExisting: (torrent: StreamTorrentRequest, location: string, title: string, previous?: string, signal?: AbortSignal, startPaused?: boolean) =>
    playDebrid({ torrent, existingOnly: true }, location, title, previous, signal, startPaused),
  debridPlay: (id: string, fileId: number, location: string, title: string, previous?: string, signal?: AbortSignal, startPaused?: boolean) =>
    playDebrid({ id, fileId }, location, title, previous, signal, startPaused),

  streamPlugins: () => call<StreamPluginInfo[]>("stream_plugins"),
  streamPluginFactory: async (id: string, version: string): Promise<StreamPluginFactory> => {
    if (inTauri()) return loadPluginScript(id, version);
    const { mockCall, mockPluginFactory } = preview ?? await loadPreview();
    return mockPluginFactory(await mockCall<string>("stream_plugin_script", { id }));
  },
  streamPluginFetch: (id: string, request: { url: string; headers?: Record<string, string> }) =>
    call<StreamPluginPage>("stream_plugin_fetch", { id, request }),
  inspectStreamTorrent: (request: StreamTorrentRequest) => call<string>("inspect_stream_torrent", { request }),
  preloadEpisode: async (location: string, target:
    | { kind: "direct"; url: string }
    | { kind: "addon"; replay: StremioReplay }
    | { kind: "existing"; torrent: StreamTorrentRequest }, signal: AbortSignal) => {
    signal.throwIfAborted();
    if (!inTauri()) return;
    const requestId = ++preloadRequest;
    const cancel = () => void emit('episode-cancel-' + requestId).catch(() => {});
    signal.addEventListener("abort", cancel, { once: true });
    try {
      await call<void>("preload_episode", { location, target, requestId });
    } finally {
      signal.removeEventListener("abort", cancel);
    }
  },
  preloadStreamTorrent: async (request: StreamTorrentRequest, signal: AbortSignal, budgetMiB?: number) => {
    signal.throwIfAborted();
    if (!inTauri()) return;
    const requestId = ++preloadRequest;
    const cancel = () => void emit(`preload-cancel-${requestId}`).catch(() => {});
    signal.addEventListener("abort", cancel, { once: true });
    try {
      await call<void>("preload_stream_torrent", { request, requestId, budgetMib: budgetMiB });
    } finally {
      signal.removeEventListener("abort", cancel);
    }
  },
  torrentReadiness: (location: string) =>
    call<{ ready: number; total: number; seconds: number | null } | null>("torrent_readiness", { location }),
  retireStreamTorrent: (url: string) => call<void>("retire_stream_torrent", { url }),
  streamPluginTorrent: (request: StreamTorrentRequest, location: string) => call<StreamTorrentStream>("stream_plugin_torrent", { request, location }),
  loadStreamSubtitle: (request: { plugin: string; url: string; language: string; name: string; target: SubtitleSelection }) =>
    call<string>("load_stream_subtitle", { request }),
  setRemoteStreamQuality: (id: number, maxHeight: number | null) =>
    call<RemoteServer>("set_remote_stream_quality", { id, maxHeight }),
  remoteLibraries: (id: number) => call<RemoteLibrary[]>("remote_libraries", { id }),
  remoteResumeRow: (id: number, next: boolean) => call<ItemSummary[]>("remote_resume_row", { id, next }),
  remoteItems: (id: number, query: ItemQuery) => call<RemoteListing>("remote_items", { id, query }),
  remoteItem: (id: number, item: number) => call<ItemSummary & Partial<ItemDetail>>("remote_item", { id, item }),
  playRemote: (id: number, items: number[], start = 0, titles?: string[], startPaused?: boolean) => call<OpenResult>("play_remote", { id, items, start, titles, startPaused }),
  /** Offline copies of server items. */
  downloads: () => call<Download[]>("downloads"),
  /** `maxHeight` asks the server for a smaller copy; `null` keeps the original file. */
  travelPolicy: (policy?: { gib: number; charging: boolean }) => call<{gib: number; charging: boolean}>("travel_policy", { policy }),
  travelCheck: (id: number, audio?: string, text?: import("./seriesTracks").TrackPreferences["subtitle"]) =>
    call<PlaybackSnapshot | null>("travel_check", { id, audio, text }),
  downloadStream: (stream: SavedStream, url: string, travel?: boolean) => call<Download>("download_stream", { stream, url, travel }),
  downloadItem: (id: number, item: number, maxHeight: number | null = null) => call<Download>("download_item", { id, item, maxHeight }),
  pauseDownload: (id: number) => call<Download>("pause_download", { id }),
  resumeDownload: (id: number) => call<Download>("resume_download", { id }),
  removeDownload: (id: number) => call<void>("remove_download", { id }),
  playDownload: (id: number, startPaused?: boolean) => call<OpenResult>("play_download", { id, startPaused }),

  playerOpen: (location: string, resume = true) => call<OpenResult>("player_open", { location, resume }),
  castQuality: (location: string, quality: import("./castDelivery").CastQuality) =>
    call<void>("cast_quality", { location, quality }),
  castPreview: (location: string, quality: import("./castDelivery").CastQuality, destination?: string) =>
    call<import("./castDelivery").Delivery>("cast_preview", { location, quality, destination }),
  castDevices: () => call<{ name: string; address: string; id?: string }[]>("cast_devices"),
  tvSessions: (id: number) => call<import("@/types/api").TvSession[]>("tv_remote", { id }),
  tvControl: (id: number, session: string, command: {action: "play" | "pause" | "stop" | "stopAfterCurrent" | "revokeDebrid"} |
    {action: "track"; audio: boolean; id: number | null; revision: number} |
    {action: "seek"; positionMs: number} | {action: "volume"; volume: number} | {action: "mute"; muted: boolean}) =>
    call<boolean>("tv_remote", { id, session, command }),
  castStreamKind: (location: string) => call<"rd" | "torrent" | "library" | null>("cast_stream_kind", { location }),
  castStart: (device: { name: string; address: string; presentation?: import("./castPresentation").CastPresentation;
    streamServer?: Pick<RemoteServer,"id"|"url"|"username"|"createdAt"> & { kind: "rd" | "torrent" | "library"; renew?: true; autoNext?: true } }, location: string, quality: "auto" | "original" | "1080p" | "720p", autoplay?: boolean) =>
    call<void>("cast_start", { ...device, location, quality, autoplay }),
  sendServerPosition: (location: string) => call<boolean>("send_server_position", { location }),
  playerState: () => call<PlaybackSnapshot | null>("player_state"),
  player: (command: PlayerCommand) => call<void>("player_command", { command }),
  playerScreenshot: (withSubtitles: boolean) => call<string>("player_screenshot", { withSubtitles }),
  playbackHistory: (limit?: number) => call<HistoryEntry[]>("playback_history", { limit }),
  resumeThumbnail: (location: string, cachedFilename?: string) => call<string | null>("resume_thumbnail", { location, cachedFilename }),
  playbackSample: (location: string, request: { kind: "scene"; review: number; seconds: number } | { kind: "seek"; seconds: number }
    | { kind: "audio" | "subtitle"; id: number }) =>
    call<ArrayBuffer>("playback_sample", { location, request }),
  previewFrames: (itemId: number) => call<ArrayBuffer | null>("preview_frames", { itemId }),
  tvInvitePhone: () => call<{ id: string; url: string }>("tv_invite_phone"),
  tvPhoneStatus: (id: string) => call<
    | { state: "scanning"; seconds: number }
    | { state: "pending"; code: number }
    | { state: "connected" | "closed" }
  >("tv_phone_status", { id }),
  tvConfirmPhone: (id: string, code: number) => call<boolean>("tv_confirm_phone", { id, code }),
  tvDisconnectPhone: (id: string | null) => call<void>("tv_disconnect_phone", { id }),
  tvVoiceSearch: () => call<boolean>("tv_voice_search"),
  tvWatchNext: () => call<boolean>("tv_watch_next"),
  tvPendingWatch: () => call<
    | { source: "library"; id: number; file: number | null }
    | { source: "stream"; location: string; title: string; position: number }
    | { source: "unavailable" } | null
  >("tv_pending_watch"),
  playbackPosition: (location: string) => call<PlaybackPosition | null>("playback_position", { location }),
  continueWatching: (limit?: number) => call<PlaybackPosition[]>("continue_watching", { limit }),
  playableExtensions: () => call<string[]>("playable_extensions"),
  storageAccess: () => call<boolean>("storage_access"),
  askForStorageAccess: () => call<void>("ask_for_storage_access"),
  /** A folder on the phone; the storage volumes (or the only one) without a path. */
  browseDevice: (path?: string) => call<DeviceFolder>("browse_device", { path }),
  /** A film of this size fills the phone's screen, or no longer does. */
  watching: (on: boolean, width: number, height: number, keepAwake: boolean) =>
    call<void>("watching", { on, width, height, keepAwake }),
  setVideoArea: (area: { x: number; y: number; width: number; height: number } | null) =>
    call<void>("set_video_area", { area }),
  videoAreaAvailable: () => call<boolean>("video_area_available"),
};

const SUBTITLES = ["srt", "ass", "ssa", "vtt", "sub", "sup", "idx"];
const IMAGES = ["jpg", "jpeg", "png", "webp"];

/** Ask the user for a media file. Returns null when cancelled. */
export async function pickMediaFile(): Promise<string | null> {
  if (isAndroid()) return pickOnDevice({ mode: "file", title: t("Open file"), extensions: await backend.playableExtensions() });
  if (!inTauri()) return window.prompt("Path or URL to open") || null;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const extensions = await backend.playableExtensions();
  const picked = await open({
    multiple: false,
    directory: false,
    filters: [
      { name: "Media", extensions },
      { name: "All files", extensions: ["*"] },
    ],
  });
  return typeof picked === "string" ? picked : null;
}

/** Ask the user for a subtitle file. */
export async function pickSubtitleFile(): Promise<string | null> {
  if (isAndroid()) return pickOnDevice({ mode: "file", title: t("Load subtitle file…"), extensions: SUBTITLES });
  if (!inTauri()) return window.prompt("Subtitle file path") || null;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const picked = await open({
    multiple: false,
    filters: [{ name: "Subtitles", extensions: SUBTITLES }],
  });
  return typeof picked === "string" ? picked : null;
}

/** Ask for an M3U playlist to import. */
export async function pickPlaylistFile(): Promise<string | null> {
  if (isAndroid()) return pickOnDevice({ mode: "file", title: t("Choose a playlist"), extensions: ["m3u", "m3u8"] });
  if (!inTauri()) return window.prompt("Playlist file (.m3u)") || null;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const picked = await open({ multiple: false, filters: [{ name: "Playlists", extensions: ["m3u", "m3u8"] }] });
  return typeof picked === "string" ? picked : null;
}

/** Ask for an image file to use as artwork. */
export async function pickImageFile(): Promise<string | null> {
  if (isAndroid()) return pickOnDevice({ mode: "file", title: t("Choose an image"), extensions: IMAGES });
  if (!inTauri()) return window.prompt("Image file (.jpg, .png, .webp)") || null;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const picked = await open({ multiple: false, filters: [{ name: "Images", extensions: IMAGES }] });
  return typeof picked === "string" ? picked : null;
}

/** Ask where to save an M3U playlist. */
export async function pickPlaylistDestination(name: string): Promise<string | null> {
  if (isAndroid()) return pickOnDevice({ mode: "save", title: t("Save playlist as"), name: `${name}.m3u8`, extensions: ["m3u", "m3u8"] });
  if (!inTauri()) return window.prompt("Save playlist as", `${name}.m3u8`) || null;
  const { save } = await import("@tauri-apps/plugin-dialog");
  return save({ defaultPath: `${name}.m3u8`, filters: [{ name: "Playlists", extensions: ["m3u8", "m3u"] }] });
}

/** Ask the user for a folder. */
export async function pickFolder(): Promise<string | null> {
  if (isAndroid()) return pickOnDevice({ mode: "folder", title: t("Choose a folder") });
  if (!inTauri()) return window.prompt("Folder path") || null;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const picked = await open({ directory: true, multiple: false });
  return typeof picked === "string" ? picked : null;
}

let dataDir: string | null = null;

/** URL for an image stored in the data directory (relative path). */
export function artUrl(relative: string | null | undefined): string | null {
  if (!relative) return null;
  if (!inTauri()) return relative.startsWith("data:") || relative.startsWith("http") ? relative : null;
  if (!dataDir) return null;
  const sep = dataDir.includes("\\") ? "\\" : "/";
  return convertFileSrc(`${dataDir}${sep}${relative.replaceAll("/", sep)}`);
}

/** Load the data directory once at start-up so `artUrl` can build paths. */
export async function initArt(): Promise<void> {
  dataDir = (await backend.appInfo()).dataDir;
}

/** Ask for a library backup (.db) to restore. */
export async function pickBackupFile(): Promise<string | null> {
  if (isAndroid()) return pickOnDevice({ mode: "file", title: t("Choose a backup"), extensions: ["db"] });
  if (!inTauri()) return window.prompt("Backup file (.db)") || null;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const picked = await open({ multiple: false, filters: [{ name: "Kinora backups", extensions: ["db"] }] });
  return typeof picked === "string" ? picked : null;
}

export async function pickDiagnosticsDestination(): Promise<string | null> {
  const name = `kinora-diagnostics-${new Date().toISOString().slice(0, 19).replaceAll(":", "-")}.json`;
  if (isAndroid()) return pickOnDevice({ mode: "save", title: t("Save diagnostics as"), name, extensions: ["json"], newFileOnly: true });
  if (!inTauri()) return name;
  const { save } = await import("@tauri-apps/plugin-dialog");
  return save({ defaultPath: name, filters: [{ name: "JSON", extensions: ["json"] }] });
}

/** Ask where to save the exported watch history (.csv or .json). */
export async function pickHistoryDestination(): Promise<string | null> {
  if (isAndroid()) return pickOnDevice({ mode: "save", title: t("Save watch history as"), name: "watch-history.csv", extensions: ["csv", "json"] });
  if (!inTauri()) return window.prompt("Save watch history as", "watch-history.csv") || null;
  const { save } = await import("@tauri-apps/plugin-dialog");
  return save({
    defaultPath: "watch-history.csv",
    filters: [
      { name: "CSV (spreadsheets)", extensions: ["csv"] },
      { name: "JSON", extensions: ["json"] },
    ],
  });
}

/** Android: ask where to save a backup of the library. */
export function pickBackupDestination(): Promise<string | null> {
  const day = new Date().toISOString().slice(0, 10);
  return pickOnDevice({ mode: "save", title: t("Save the backup as"), name: `kinora-${day}.db`, extensions: ["db"] });
}
