// In-memory stand-in for the Rust backend, used when the UI runs in a normal
// browser (`npm run dev` without Tauri) and in UI tests. It simulates enough
// behaviour to exercise every screen; it never touches real files.

import type { StreamCatalogueEntry, StreamReplay, StreamTitle, SavedStream, AppSettings, HistoryEntry, ItemQuery, Library, PlaybackPosition, PickableArt, PlaybackSnapshot, PlayerCommand, QueueCommand, QueueView, SearchQuery } from "@/types/api";
import * as lib from "./mockLibrary";
import { listCommand, playlistQueue, resetLists } from "./mockLists";
import { networkCommand, resetNetwork } from "./mockNetwork";
import { deviceCommand, resetDevice } from "./mockDevice";
import { pluginCommand } from "./mockPlugins";
import { downloadCommand, downloadLocation, remoteCommand, remoteLocations, resetRemote } from "./mockRemote";

export { mockPluginFactory } from "./mockPlugins";

/** A restore staged in the browser preview (lost on reload). */
let mockRestorePending = false;

const profileEntries = new Map<string, import("@/types/api").ProfileEntry>();
type Handler = (payload: unknown) => void;
const listeners = new Map<string, Set<Handler>>();
let queue: QueueView = { entries: [], current: null, repeat: "off", hasNext: false, hasPrevious: false };

export function emit(event: string, payload: unknown) {
  listeners.get(event)?.forEach((h) => h(payload));
}

export function mockListen(event: string, handler: Handler): Promise<() => void> {
  if (!listeners.has(event)) listeners.set(event, new Set());
  listeners.get(event)!.add(handler);
  return Promise.resolve(() => listeners.get(event)?.delete(handler));
}

export const defaultSettings = (): AppSettings => ({
  interface: {
    theme: "dark",
    home_order: [],
    home_sections: [
      "continue_watching",
      "recently_added_movies",
      "recently_added_shows",
      "recently_added",
      "recently_watched",
      "favorites",
    ],
    poster_size: "medium",
    reduce_motion: false,
    separate_stream_tabs: true,
    hide_spoilers: false,
    tv_previews: false,
    tv_watch_next: false,
    language: "en",
  },
  playback: {
    hardware_decoding: "auto-safe",
    video_surface: "window",
    default_volume: 100,
    default_speed: 1,
    autoplay_stream_episodes: true,
    auto_skip_intro: false,
    cast_receiver_id: "",
    tv_match_frame_rate: true,
    tv_match_hdr: true,
    tv_surround: true,
    audio_mode: "original",
    preload_stream_episodes: true,
    resume_threshold_percent: 2,
    watched_threshold_percent: 90,
    audio_languages: [],
    seek_step_seconds: 10,
    audio_device: "auto",
  },
  library: { watch_folders: true, scan_on_startup: false, generate_thumbnails: true, network_rescan_minutes: 60 },
  metadata: { online_lookup: true, language: "en-US", tmdb_api_key: null, enabled_providers: ["tmdb", "tvmaze", "musicbrainz"] },
  subtitles: { providers: null, translation_endpoint: "", languages: [], auto_select: true, font_scale: 1, font: "sans-serif", color: "#FFFFFF", border_color: "#000000",
    background_color: "#000000", background_opacity: 0, position: 100 },
});

const idleSnapshot = (): PlaybackSnapshot => ({
  location: null,
  mediaTitle: null,
  idle: true,
  paused: false,
  buffering: false,
  cacheSeconds: null,
  position: 0,
  duration: null,
  volume: 100,
  muted: false,
  speed: 1,
  tracks: [],
  audioTrack: null,
  subtitleTrack: null,
  secondarySubtitleTrack: null,
  videoTrack: null,
  subtitleDelay: 0,
  audioDelay: 0,
  chapters: [],
  chapter: null,
  abLoopA: null,
  abLoopB: null,
  fullscreen: false,
  onTop: false,
  hwdec: null,
  videoCodec: null,
  width: null,
  height: null,
  aspectOverride: "no",
  audioDevice: "auto",
  audioDevices: [{ name: "auto", description: "Autoselect device" }],
  hasVideo: false,
});

const now = () => Math.floor(Date.now() / 1000);

const db = {
  settings: defaultSettings(),
  libraries: [] as Library[],
  nextId: 1,
  history: [] as HistoryEntry[],
  positions: [] as PlaybackPosition[],
  savedStreams: [] as SavedStream[],
  replays: new Map<string, StreamReplay>(),
  streamTitles: [] as StreamTitle[],
  catalogue: new Map<string, StreamCatalogueEntry>(),
  snapshot: null as PlaybackSnapshot | null,
};

let ticker: ReturnType<typeof setInterval> | null = null;

function publish() {
  if (db.snapshot) emit("player://state", { ...db.snapshot });
}

function openMock(location: string): PlaybackSnapshot {
  const name = location.split(/[\\/]/).pop() ?? location;
  const isAudio = /\.(mp3|flac|wav|aac|m4a|ogg|opus)$/i.test(name);
  return {
    ...idleSnapshot(),
    location,
    mediaTitle: name.replace(/\.[^.]+$/, ""),
    idle: false,
    duration: isAudio ? 214 : 5832,
    hasVideo: !isAudio,
    width: isAudio ? null : 1920,
    height: isAudio ? null : 1080,
    videoCodec: isAudio ? null : "HEVC",
    hwdec: isAudio ? null : "vaapi",
    videoTrack: isAudio ? null : 1,
    audioTrack: 1,
    subtitleTrack: isAudio ? null : 1,
    tracks: isAudio
      ? [{ id: 1, kind: "audio", title: null, language: null, codec: "flac", default: true, forced: false, external: false, selected: true, channels: 2, width: null, height: null }]
      : [
          { id: 1, kind: "video", title: null, language: null, codec: "hevc", default: true, forced: false, external: false, selected: true, channels: null, width: 1920, height: 1080 },
          { id: 1, kind: "audio", title: "Surround 5.1", language: "eng", codec: "eac3", default: true, forced: false, external: false, selected: true, channels: 6, width: null, height: null },
          { id: 2, kind: "audio", title: "Commentary", language: "eng", codec: "aac", default: false, forced: false, external: false, selected: false, channels: 2, width: null, height: null },
          { id: 1, kind: "subtitle", title: null, language: "eng", codec: "subrip", default: true, forced: false, external: false, selected: true, channels: null, width: null, height: null },
          { id: 2, kind: "subtitle", title: "SDH", language: "swe", codec: "ass", default: false, forced: false, external: false, selected: false, channels: null, width: null, height: null },
        ],
    chapters: isAudio ? [] : [
      { title: "Opening", time: 0 },
      { title: "The Harbour", time: 1260 },
      { title: "Nightfall", time: 3120 },
      { title: "Credits", time: 5580 },
    ],
    chapter: isAudio ? null : 0,
  };
}

function command(c: PlayerCommand) {
  const s = db.snapshot;
  if (!s || s.idle) throw { kind: "playback", message: "nothing is playing" };
  switch (c.type) {
    case "resolve_resume":
      if (s.resumeReview?.id !== c.id) throw new Error("Resume request expired");
      if (c.seconds === null) { stopMock("stopped"); return; }
      delete s.resumeReview;
      s.position = c.seconds;
      s.paused = false;
      break;
    case "play": s.paused = false; break;
    case "pause": s.paused = true; break;
    case "toggle_pause": s.paused = !s.paused; break;
    case "stop": stopMock("stopped"); return;
    case "seek_to": s.position = Math.max(0, Math.min(c.seconds, s.duration ?? 0)); break;
    case "seek_by": s.position = Math.max(0, Math.min(s.position + c.seconds, s.duration ?? 0)); break;
    case "frame_step": s.position += 1 / 24; s.paused = true; break;
    case "frame_back_step": s.position = Math.max(0, s.position - 1 / 24); s.paused = true; break;
    case "set_volume": s.volume = Math.max(0, Math.min(150, c.volume)); break;
    case "set_muted": s.muted = c.muted; break;
    case "set_speed": s.speed = c.speed; break;
    case "set_audio_track": s.audioTrack = c.id; break;
    case "set_subtitle_track":
      s.subtitleTrack = c.id;
      if (c.id == null || c.id === s.secondarySubtitleTrack) s.secondarySubtitleTrack = null;
      break;
    case "set_secondary_subtitle_track":
      if (c.id != null && (c.id === s.subtitleTrack || s.subtitleTrack == null)) throw new Error("Choose a different second subtitle.");
      s.secondarySubtitleTrack = c.id;
      break;
    case "add_subtitle": {
      const id = Math.max(0, ...s.tracks.filter((t) => t.kind === "subtitle").map((t) => t.id)) + 1;
      s.tracks = [...s.tracks, { id, kind: "subtitle", title: c.path.split(/[\\/]/).pop() ?? c.path, language: null, codec: "subrip", default: false, forced: false, external: true, selected: true, channels: null, width: null, height: null }];
      s.subtitleTrack = id;
      break;
    }
    case "set_subtitle_delay": s.subtitleDelay = c.seconds; break;
    case "set_audio_delay": s.audioDelay = c.seconds; break;
    case "set_chapter": s.chapter = c.index; s.position = s.chapters[c.index]?.time ?? s.position; break;
    case "step_chapter": {
      const i = Math.max(0, Math.min((s.chapter ?? 0) + c.delta, s.chapters.length - 1));
      s.chapter = i; s.position = s.chapters[i]?.time ?? s.position; break;
    }
    case "cycle_ab_loop":
      if (s.abLoopA === null) s.abLoopA = s.position;
      else if (s.abLoopB === null) s.abLoopB = s.position;
      else { s.abLoopA = null; s.abLoopB = null; }
      break;
    case "clear_ab_loop": s.abLoopA = null; s.abLoopB = null; break;
    case "set_aspect": s.aspectOverride = c.aspect; break;
    case "set_audio_device": s.audioDevice = c.name; break;
    case "set_fullscreen": s.fullscreen = c.fullscreen; break;
    case "set_on_top": s.onTop = c.onTop; break;
    case "set_hwdec": s.hwdec = c.hwdec === "no" ? null : "vaapi"; break;
    case "set_video_adjustments": break;
  }
  publish();
}

function stopMock(reason: "stopped" | "eof") {
  const s = db.snapshot;
  if (!s?.location) return;
  const completed = reason === "eof" || (s.location.startsWith("kinora-stream://") && !!s.duration &&
    s.position * 100 / s.duration >= db.settings.playback.watched_threshold_percent);
  const entry = db.history[0];
  if (entry && entry.endedAt === null) {
    entry.endedAt = now();
    entry.positionMs = Math.round(s.position * 1000);
    entry.completed = completed;
  }
  db.positions = db.positions.filter((p) => p.location !== s.location);
  if (!completed && s.position > 0) {
    db.positions.unshift({
      location: s.location, fileId: null, positionMs: Math.round(s.position * 1000),
      durationMs: s.duration ? Math.round(s.duration * 1000) : null, audioTrack: s.audioTrack,
      subtitleTrack: s.subtitleTrack, subtitleDelayMs: 0, audioDelayMs: 0, updatedAt: now(),
    });
  }
  emit("player://ended", { location: s.location, reason, position: s.position });
  const item = queue.entries.find(row => row.location === s.location && row.kind === "episode");
  if (item?.itemId != null) {
    if (completed) lib.setWatched(item.itemId, true);
    emit("player://library-progress", { itemId: item.itemId });
  }
  emit("player://stream-progress", s.location);
  db.snapshot = idleSnapshot();
  publish();
}

const answers = new Map<string, () => unknown>();

/** Tests only: answer a command with this instead, until `resetMock` or `null`. */
export function answerWith(command: string, answer: (() => unknown) | null) {
  if (answer) answers.set(command, answer);
  else answers.delete(command);
}

export async function mockCall<T>(command_: string, args: Record<string, unknown> = {}): Promise<T> {
  const fixed = answers.get(command_);
  if (fixed) return structuredClone(fixed()) as T;
  const r = (v: unknown) => Promise.resolve(structuredClone(v) as T);
  switch (command_) {
    case "app_info":
      return r({ name: "Kinora", version: "0.1.0", dataDir: "(browser preview)", schemaVersion: 1, os: "browser", arch: "wasm" });
    case "backup_database":
      return r("(browser preview)/backups/library.db");
    case "restore_status":
      return r({ pending: mockRestorePending, previousKeptAt: null });
    case "restore_database":
      mockRestorePending = true;
      return r(10);
    case "cancel_restore": {
      const was = mockRestorePending;
      mockRestorePending = false;
      return r(was);
    }
    case "restart_app":
      window.location.reload();
      return r(null);
    case "export_diagnostics": {
      const file = new Blob([JSON.stringify({ os: "browser", measurements: args.report }, null, 2)], { type: "application/json" });
      const link = document.createElement("a");
      link.download = String(args.destination);
      link.href = URL.createObjectURL(file);
      link.click();
      setTimeout(() => URL.revokeObjectURL(link.href), 1000);
      return r(null);
    }
    case "export_history":
      return r(db.history?.length ?? 0);
    case "get_settings":
      return r(db.settings);
    case "save_settings":
      db.settings = structuredClone(args.settings as AppSettings);
      return r(db.settings);
    case "list_libraries":
      return r(db.libraries);
    case "create_library": {
      const name = String(args.name ?? "").trim();
      if (!name) throw { kind: "invalid", message: "invalid data: library name must not be empty" };
      const lib: Library = { id: db.nextId++, name, kind: args.kind as Library["kind"], position: db.libraries.length, createdAt: now(), folders: [] };
      db.libraries.push(lib);
      return r(lib);
    }
    case "rename_library": {
      const library = db.libraries.find((l) => l.id === args.id);
      if (library) library.name = String(args.name);
      return r(null);
    }
    case "delete_library":
      db.libraries = db.libraries.filter((l) => l.id !== args.id);
      lib.removeLibrary(Number(args.id));
      return r(null);
    case "add_library_folder": {
      const library = db.libraries.find((l) => l.id === args.libraryId);
      if (!library) throw { kind: "not_found", message: "library not found" };
      const folder = { id: db.nextId++, libraryId: library.id, path: String(args.path), lastScannedAt: now() };
      library.folders.push(folder);
      if (library.folders.length === 1) {
        emit("library://scan", { type: "started", libraryId: library.id });
        lib.populate(library.id, library.kind);
        setTimeout(() => {
          emit("library://scan", { type: "finished", report: { libraryId: library.id, added: 12, updated: 0, unchanged: 0, missing: 0, restored: 0, thumbnails: 0, localArtwork: 0, nfoFiles: 0, removedItems: 0, errors: [], skipped: [], cancelled: false, durationMs: 800 } });
          emit("library://changed", library.id);
        }, 600);
      }
      return r(folder);
    }
    case "remove_library_folder":
      db.libraries.forEach((l) => (l.folders = l.folders.filter((f) => f.id !== args.folderId)));
      return r(null);
    case "player_open": {
      const location = String(args.location ?? "").trim();
      if (!location) throw { kind: "invalid", message: "nothing to open" };
      if (db.snapshot?.location) stopMock("stopped");
      if (!args.fromQueue) {
        queue = { entries: [{ itemId: null, location, title: location.split(/[\\/]/).pop() ?? location, subtitle: null, kind: null, durationMs: null }], current: 0, repeat: "off", hasNext: false, hasPrevious: false };
        emit("player://queue", queue);
      }
      const saved = db.positions.find((p) => p.location === location);
      db.snapshot = openMock(location);
      db.snapshot.paused = !!args.startPaused;
      if (location.startsWith("kinora-stream://") && queue.current != null) {
        db.snapshot.mediaTitle = queue.entries[queue.current]?.title ?? db.snapshot.mediaTitle;
      }
      const start = args.resume !== false && saved ? saved.positionMs / 1000 : 0;
      db.snapshot.position = start;
      db.history.unshift({ id: db.nextId++, location, title: db.snapshot.mediaTitle, fileId: null, itemId: null, startedAt: now(), endedAt: null, positionMs: null, durationMs: db.snapshot.duration ? db.snapshot.duration * 1000 : null, completed: false });
      if (!ticker) {
        ticker = setInterval(() => {
          const s = db.snapshot;
          if (!s || s.idle || s.paused) return;
          s.position += 0.25 * s.speed;
          if (s.duration && s.position >= s.duration) stopMock("eof");
          else publish();
        }, 250);
      }
      publish();
      return r({ location, start });
    }
    case "list_items":
      return r(lib.listItems(args.query as ItemQuery));
    case "count_items":
      return r(lib.countItems(args.query as ItemQuery));
    case "search_page":
      return r(lib.search(args.query as SearchQuery));
    // The list only, kept for scripts that search without paging.
    case "search": {
      const query: SearchQuery = { text: String(args.text ?? "") };
      if (args.perKind !== undefined) query.limit = Number(args.perKind);
      return r(lib.search(query).items);
    }
    case "person":
      return r(lib.person(Number(args.id)));
    case "item_detail":
      return r(lib.detail(Number(args.id)));
    case "home_rows":
      return r(lib.homeRows());
    case "play_item": {
      const d = lib.detail(Number(args.id));
      const path = d.files[0]?.path;
      if (!path) throw { kind: "not_found", message: "nothing to play" };
      const showId = d.kind === "episode" ? lib.items.find(i => i.id === d.parentId)?.parentId ?? undefined : undefined;
      queue = { entries: [{ itemId: d.id, showId, location: path, title: d.title, subtitle: d.parentTitle, kind: d.kind, durationMs: d.runtimeMs }], current: 0, repeat: "off", hasNext: false, hasPrevious: false };
      emit("player://queue", queue);
      return mockCall<T>("player_open", { location: path, resume: args.resume, fromQueue: true, startPaused: args.startPaused });
    }
    case "play_playlist": {
      const entries = playlistQueue(Number(args.id));
      if (!entries.length) throw { kind: "invalid", message: "invalid data: the playlist has nothing that can be played" };
      const start = Math.min(Number(args.start ?? 0), entries.length - 1);
      queue = { entries, current: start, repeat: "off", hasNext: start + 1 < entries.length, hasPrevious: start > 0 };
      emit("player://queue", queue);
      return mockCall<T>("player_open", { location: entries[start]!.location, resume: true, fromQueue: true });
    }
    case "play_items": {
      const entries = (args.ids as number[]).map((id) => lib.detail(id)).filter((d) => d.files[0]).map((d) => ({ itemId: d.id, location: d.files[0]!.path, title: d.title, subtitle: d.parentTitle, kind: d.kind, durationMs: d.runtimeMs }));
      if (!entries.length) throw { kind: "not_found", message: "nothing to play" };
      const start = Math.min(Number(args.start ?? 0), entries.length - 1);
      queue = { entries, current: start, repeat: "off", hasNext: start + 1 < entries.length, hasPrevious: start > 0 };
      emit("player://queue", queue);
      return mockCall<T>("player_open", { location: entries[start]!.location, resume: true, fromQueue: true });
    }
    case "profile_entries":
      return r([...profileEntries.values()]);
    case "save_profile_values": {
      for (const value of args.values as import("@/types/api").ProfileValue[]) {
        const key = value.kind + ("location" in value ? value.location : "");
        profileEntries.set(key, { value, revision: (profileEntries.get(key)?.revision ?? 0) + 1 });
        if (value.kind === "guide") db.catalogue.set(value.location, { ...value, poster: null });
      }
      return r(undefined);
    }
    case "catalogue_versions":
      return r([]);
    case "play_catalogue_version":
      return mockCall<T>("player_open", {location: args.location, resume: true});
    case "remember_stream_catalogue": {
      const entry = args.entry as StreamCatalogueEntry;
      const old = db.catalogue.get(entry.location);
      db.catalogue.set(entry.location, {
        ...entry, year: entry.year ?? old?.year ?? null, poster: entry.poster ?? old?.poster ?? null,
        episodes: entry.episodes.length ? entry.episodes : old?.episodes ?? [],
      });
      return r(null);
    }
    case "stream_activity": {
      const watched = new Set(db.history.filter((h) => h.completed && h.location.includes("/series/")).map((h) => h.location));
      const positions = new Map(db.positions.filter((p) => p.positionMs > 0).map((p) => [p.location, p]));
      const playback = [...new Set([...positions.keys(), ...watched])].filter((key) => key.startsWith("kinora-stream://v1/"))
        .map((location) => ({
          location, title: db.history.find((h) => h.location === location)?.title ?? null,
          watched: watched.has(location), positionMs: positions.get(location)?.positionMs ?? 0,
          durationMs: positions.get(location)?.durationMs ?? null,
        }));
      return r({ playback, catalogue: [...db.catalogue.values()] });
    }
    case "stream_titles":
      return r(db.streamTitles.filter((s) => !args.location || s.location === args.location));
    case "set_stream_title": {
      const item = args.item as StreamTitle;
      db.streamTitles = db.streamTitles.filter((s) => s.location !== item.location);
      if (args.saved) db.streamTitles.unshift(item);
      return r(null);
    }
    case "next_for_show": {
      const seasons = lib.items.filter((i) => i.parentId === args.id && i.kind === "season");
      return r(lib.items.filter((e) => e.kind === "episode" && !e.missing && !e.watched && seasons.some((s) => e.parentId === s.id))
        .sort((a,b) => (a.seasonNumber || 1000) - (b.seasonNumber || 1000) || (a.episodeNumber ?? 0) - (b.episodeNumber ?? 0))[0] ?? null);
    }
    case "download_space": return r(null);
    case "preload_wifi": return r(true);
    case "set_stream_watched": {
      for (const [season, episode] of args.episodes as [number, number][]) {
        const location = args.location + "/" + season + "/" + episode;
        if (args.watched) {
          db.positions = db.positions.filter((p) => p.location !== location);
          if (!db.history.some((h) => h.location === location && h.completed))
            db.history.unshift({ id: db.nextId++, location, title: null, fileId: null, itemId: null, startedAt: now(), endedAt: now(), positionMs: null, durationMs: null, completed: true });
        } else for (const h of db.history) if (h.location === location) h.completed = false;
      }
      emit("player://stream-progress", args.location);
      return r(null);
    }
    case "stream_progress": {
      const matches = (location: string) => location === args.location || location.startsWith(args.location + "/");
      const watched = new Set(db.history.filter((h) => h.completed && matches(h.location)).map((h) => h.location));
      const positions = new Map(db.positions.filter((p) => matches(p.location)).map((p) => [p.location, p]));
      return r([...new Set([...watched, ...positions.keys()])].map((location) => ({
        location, watched: watched.has(location), positionMs: positions.get(location)?.positionMs ?? 0,
        durationMs: positions.get(location)?.durationMs ?? null,
      })));
    }
    case "saved_streams":
      return r(db.savedStreams.filter((s) => !args.location || s.location === args.location));
    case "download_stream":
    case "save_stream": {
      const copy = command_ === "download_stream" ? downloadCommand(command_, args) : null;
      const stream = args.stream as SavedStream;
      db.savedStreams = [stream, ...db.savedStreams.filter((s) => s.location !== stream.location)];
      return r(copy);
    }
    case "remove_saved_stream":
      db.savedStreams = db.savedStreams.filter((s) => s.location !== args.location);
      return r(null);
    case "stremio_list": return r([]);
    case "stremio_install": throw new Error("addon_native");
    case "stremio_play": return mockCall<T>("play_stream", args.request as Record<string, unknown>);
    case "debrid_connected": return r(false);
    case "debrid_provider": return r("off");
    case "stream_segments": return r(null);
    case "check_play_source": return r(null);
    case "stream_replay":
      return r(db.positions.some((p) => p.location === args.location) ? db.replays.get(String(args.location)) ?? null : null);
    case "debrid_play": {
      const request = args.request as { location: string; title: string; id: string; fileId: number; torrent?: unknown };
      if (request.torrent) throw new Error("rd_pending");
      const replay = db.replays.get(request.location);
      const filename = replay?.kind === "debrid" ? replay.filename : request.title;
      const opened = await mockCall<object>("play_stream", { ...request, replay: {
        kind: "debrid", id: request.id, fileId: request.fileId, filename,
      } });
      return r({ ...opened, filename, size: 0 });
    }
    case "play_stream": {
      if (args.replay) db.replays.set(String(args.location), args.replay as StreamReplay);
      else db.replays.delete(String(args.location));
      const old = db.positions.find((p) => p.location === args.previous && p.fileId == null);
      if (old && !db.positions.some((p) => p.location === args.location)) old.location = String(args.location);
      return mockCall<T>("play_locations", { locations: [args.location], titles: [args.title], start: 0, startPaused: args.startPaused });
    }
    case "play_locations": {
      const locations = (args.locations as string[]).filter(Boolean);
      if (!locations.length) throw { kind: "invalid", message: "nothing to play" };
      const titles = (args.titles as string[] | undefined) ?? [];
      const entries = locations.map((location, i) => ({ itemId: null, location, title: titles[i]?.trim() || (location.split("/").pop() ?? location), subtitle: null, kind: null, durationMs: null }));
      const start = Math.min(Number(args.start ?? 0), entries.length - 1);
      queue = { entries, current: start, repeat: "off", hasNext: start + 1 < entries.length, hasPrevious: start > 0 };
      emit("player://queue", queue);
      return mockCall<T>("player_open", { location: entries[start]!.location, resume: true, fromQueue: true, startPaused: args.startPaused });
    }
    case "play_remote":
      return mockCall<T>("play_locations", { locations: remoteLocations(args.id, args.items as number[]), start: args.start, titles: args.titles });
    case "play_download": {
      const { location, title } = downloadLocation(args.id);
      return mockCall<T>("play_locations", { locations: [location], start: 0, titles: [title], startPaused: args.startPaused });
    }
    case "play_version":
      return mockCall<T>("play_item", { id: args.id, resume: args.resume });
    case "set_preferred_file":
      return r(null);
    case "queue_state":
      return r(queue);
    case "queue_add": {
      const ids = args.ids as number[];
      const added = ids.map((id) => lib.detail(id)).filter((d) => d.files[0]).map((d) => ({ itemId: d.id, location: d.files[0]!.path, title: d.title, subtitle: d.parentTitle, kind: d.kind, durationMs: d.runtimeMs }));
      const at = args.next && queue.current != null ? queue.current + 1 : queue.entries.length;
      queue.entries.splice(at, 0, ...added);
      queue.hasNext = queue.current != null && queue.current + 1 < queue.entries.length;
      emit("player://queue", queue);
      return r(added.length);
    }
    case "queue_command": {
      const c = args.command as QueueCommand;
      if (c.type === "stop_after_current" && queue.current != null && queue.entries[queue.current]?.location === c.location)
        queue = { ...queue, stopAfterCurrent: true };
      if (c.type === "set_repeat") queue.repeat = c.mode;
      if (c.type === "remove" && c.index !== queue.current) queue.entries.splice(c.index, 1);
      if (c.type === "clear_upcoming") queue.entries = queue.current != null ? [queue.entries[queue.current]!] : [];
      if (c.type === "clear_upcoming") queue.current = queue.entries.length ? 0 : null;
      const target = c.type === "next" ? (queue.current ?? -1) + 1 : c.type === "previous" ? (queue.current ?? 1) - 1 : c.type === "jump" ? c.index : null;
      if (target != null && queue.entries[target]) {
        queue.stopAfterCurrent = false;
        queue.current = target;
        await mockCall("player_open", { location: queue.entries[target]!.location, resume: true, fromQueue: true });
      }
      queue.hasNext = queue.current != null && queue.current + 1 < queue.entries.length;
      queue.hasPrevious = (queue.current ?? 0) > 0;
      emit("player://queue", queue);
      return r(queue);
    }
    case "set_watched":
      lib.setWatched(Number(args.id), Boolean(args.watched));
      return r(null);
    case "set_favorite":
      lib.setFavorite(Number(args.id), Boolean(args.favorite));
      return r(null);
    case "edit_item":
      lib.edit(Number(args.id), args.edit as { title?: string });
      return r(lib.detail(Number(args.id)));
    case "genres":
      return r(["Drama", "Mystery"]);
    case "scan_library":
      emit("library://scan", { type: "started", libraryId: args.id });
      setTimeout(() => emit("library://scan", { type: "finished", report: { libraryId: args.id, added: 0, updated: 0, unchanged: 8, missing: 0, restored: 0, thumbnails: 0, localArtwork: 0, nfoFiles: 0, removedItems: 0, errors: [], skipped: [], cancelled: false, durationMs: 300 } }), 400);
      return r(true);
    case "cancel_scan":
      return r(false);
    case "match_library": {
      const libraryId = Number(args.id);
      const pending = lib.items.filter((i) => i.libraryId === libraryId && ["movie", "show", "album", "artist"].includes(i.kind));
      emit("library://metadata", { type: "progress", libraryId, done: 0, total: pending.length, current: pending[0]?.title ?? "" });
      setTimeout(() => {
        emit("library://metadata", { type: "finished", libraryId, report: { libraryId, matched: 0, noMatch: 0, skipped: pending.length, errors: [], cancelled: false, stopped: "the browser preview has no network lookups" } });
        emit("library://changed", libraryId);
      }, 400);
      return r(true);
    }
    case "cancel_matching":
      return r(false);
    case "running_matches":
      return r([]);
    case "search_metadata":
      return r(lib.searchCandidates(Number(args.itemId), args.query as string | undefined));
    case "apply_match":
      lib.applyMatch(Number(args.itemId), String(args.provider), String(args.providerId));
      return r(lib.detail(Number(args.itemId)));
    case "merge_items": {
      // The preview keeps no files; the duplicate simply goes away.
      const i = lib.items.findIndex((x) => x.id === Number(args.source));
      if (i >= 0) lib.items.splice(i, 1);
      return r(lib.detail(Number(args.target)));
    }
    case "split_file":
    case "move_episode":
      return Promise.reject(new Error("The browser preview cannot regroup files."));
    case "artwork_choices":
      return r(lib.artworkChoices(Number(args.itemId)));
    case "choose_artwork":
      lib.chooseArtwork(Number(args.itemId), args.kind as PickableArt, String(args.url));
      return r(lib.detail(Number(args.itemId)));
    case "artwork_from_file":
      return Promise.reject(new Error("The browser preview cannot read image files."));
    case "reset_artwork":
      lib.chooseArtwork(Number(args.itemId), args.kind as PickableArt, null);
      return r(lib.detail(Number(args.itemId)));
    case "refresh_item_metadata":
      return r({ type: "skipped", reason: "the browser preview has no network lookups" });
    case "running_scans":
      return r([]);
    case "cast_preview":
      return r(args.destination ? "server" : ["720p", "1080p"].includes(String(args.quality)) ? "encode" : "direct");
    case "cast_stream_kind":
      return r(null);
    case "tv_remote":
    case "cast_devices":
      return r([]);
    case "cast_quality":
    case "cast_start":
      return Promise.reject(new Error("Chromecast requires the Kinora app."));
    case "subtitle_tool":
      throw new Error("Subtitle analysis requires the native player.");
    case "subtitle_query": {
      const current = queue.current != null && queue.entries[queue.current];
      if (!current) throw new Error("Nothing is playing.");
      return r({ title: current.title, year: null, season: null, episode: null, fileName: null, languages: db.settings.subtitles.languages });
    }
    case "travel_policy": return r(args.policy ?? { gib: 10, charging: false });
    case "travel_check": return r(null);
    case "screen_exchange":
      return r(null);
    case "player_state":
      return r(db.snapshot);
    case "player_command":
      command(args.command as PlayerCommand);
      return r(null);
    case "player_screenshot":
      return r("(browser preview)/screenshots/kinora.png");
    case "playback_history":
      return r(db.history.slice(0, Number(args.limit ?? 50)));
    case "playback_sample":
      return r(new ArrayBuffer(0));
    case "preview_frames":
    case "resume_thumbnail":
      return r(null);
    case "tv_invite_phone":
      throw new Error("TV network unavailable");
    case "tv_phone_status":
      return r({ state: "closed" });
    case "tv_confirm_phone":
      return r(false);
    case "tv_disconnect_phone":
      return r(null);
    case "tv_voice_search":
      return r(false);
    case "tv_watch_next":
      return r(true);
    case "tv_pending_watch":
      return r(null);
    case "playback_position":
      return r(db.positions.find((p) => p.location === args.location) ?? null);
    case "continue_watching":
      return r(db.positions.slice(0, Number(args.limit ?? 20)));
    case "set_video_area":
      return r(null);
    case "video_area_available":
      return r(false);
    case "playable_extensions":
      return r(["mkv", "mp4", "avi", "mov", "webm", "mp3", "flac"]);
    default: {
      let v = listCommand(command_, args);
      if (v === undefined) v = networkCommand(command_, args);
      if (v === undefined) v = remoteCommand(command_, args);
      if (v === undefined) v = downloadCommand(command_, args);
      if (v === undefined) v = pluginCommand(command_, args);
      if (v === undefined) v = deviceCommand(command_, args);
      if (v !== undefined) return r(v);
      throw { kind: "internal", message: `mock backend has no command ${command_}` };
    }
  }
}

/** Reset mock state between tests. */
export function resetMock() {
  answers.clear();
  db.settings = defaultSettings();
  db.libraries = [];
  db.history = [];
  db.positions = [];
  db.savedStreams = [];
  db.replays.clear();
  db.streamTitles = [];
  db.catalogue.clear();
  profileEntries.clear();
  db.snapshot = null;
  db.nextId = 1;
  lib.reset();
  resetLists();
  resetNetwork();
  resetRemote();
  resetDevice();
  if (ticker) clearInterval(ticker);
  ticker = null;
}
