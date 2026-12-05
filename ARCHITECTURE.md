# Architecture

Kinora is built from separate subsystems that talk through narrow interfaces. It follows three rules:

1. **Playback never depends on the library.** Any file or URL can be played without indexing it. Resume points are keyed by location, not by library item.
2. **The core never depends on the UI.** Every Rust crate except `src-tauri` is usable without Tauri. This is what lets the planned media server (phase 6) run headless with the same crates.
3. **Local first.** Everything works offline. Network features (metadata, remote libraries, the server) are optional layers.

## Overview

```
┌──────────────────────────── Tauri window (WebView) ─────────────────────────────┐
│  React + TypeScript UI                                                           │
│  pages/ ── stores/ (zustand) ── services/backend.ts ── invoke() / listen()       │
└───────────────────────────────────────┬──────────────────────────────────────────┘
                                        │ IPC: commands (request/response)
                                        │      events  (player://*, library://*)
┌───────────────────────────────────────▼──────────────────────────────────────────┐
│ src-tauri  (package `kinora`, the only crate that knows about Tauri)            │
│   commands/*   thin adapters: validate input, call a crate, map errors          │
│   PlaybackService   owns the Player, saves resume points and history            │
│   LibraryService    runs scans in the background, owns the folder watcher       │
│   AppState          paths, database, current settings                           │
└──────┬───────────────────┬────────────────────┬────────────────────┬────────────┘
       │                   │                    │                    │
┌──────▼───────┐   ┌───────▼────────┐   ┌───────▼────────┐   ┌───────▼────────┐
│kinora-playback│  │ kinora-library │   │   kinora-db    │   │  kinora-core   │
│ libmpv wrapper│  │ scan + watch   │──▶│ SQLite (sqlx)  │   │ paths, settings│
│ event thread  │  └───────┬────────┘   │ migrations     │   │ logging, kinds │
└──────┬───────┘          │            └────────────────┘   └────────────────┘
       │           ┌───────▼────────┐
    libmpv         │  kinora-media  │── ffprobe / ffmpeg (subprocesses)
                   │ probe, identify│── hunch (filename parsing)
                   │ subs, thumbs   │
                   └────────────────┘
```

Planned crates, documented in [ROADMAP.md](ROADMAP.md):

- `kinora-metadata`: provider trait, TMDB/TVmaze/MusicBrainz clients, rate limiting, caching
- `kinora-network`: SMB/WebDAV/DLNA sources
- `kinora-server`: HTTP API, auth, transcoding sessions
- `kinora-plugins`: WASM host with a permission system

## Crates

### `kinora-core`

This crate holds what every other crate needs and has no I/O beyond the filesystem.

- **`AppPaths`** decides where the data folder is (OS default or `KINORA_DATA_DIR`) and where its sub-folders are: the database, `cache/thumbnails`, `cache/artwork`, `logs`, `screenshots`, `backups` and `plugins`.
- **`AppSettings`** holds the typed settings, split into sections (`interface`, `playback`, `library`, `metadata`, `subtitles`). It validates values and serialises each section independently, so a corrupt section falls back to defaults without losing the others.
- **`MediaKind` / `LibraryKind`** decide which file extensions each library type accepts.
- **`logging`** sends logs to stderr and to a daily rolling file in `logs/`.

### `kinora-db`

This crate is the only one that writes SQL. It wraps a `sqlx::SqlitePool` behind a `Database` type whose methods are grouped by area:

| Module | Responsibility |
| --- | --- |
| `settings.rs` | Load and save settings (one JSON document per section) |
| `libraries.rs` | Libraries and their folders |
| `media.rs` | Files, streams and subtitles found by scans. Places files in the item hierarchy and prunes empty items. Watched and favourite state, artwork |
| `browse.rs` | Read models for the UI: `ItemSummary` lists with filters, sorting and FTS search, `ItemDetail`, next up, manual edits |
| `playback.rs` | Resume points and watch history |
| `backup.rs` | `VACUUM INTO` backups and verification |

Connection setup:

- WAL journal, `synchronous=NORMAL`, foreign keys on, a 5 s busy timeout, up to 8 connections.
- Write transactions start with `BEGIN IMMEDIATE` (`Database::write_tx`). A deferred transaction that reads first and then writes fails at once with `SQLITE_BUSY` when another connection has committed in between, and the busy timeout cannot help in that case. This was found when two library scans ran at the same time.
- Migrations are embedded (`sqlx::migrate!`) and run at open.

The schema is described in [DATABASE_SCHEMA.md](DATABASE_SCHEMA.md).

### `kinora-media`

This crate has no database access. It works on single files.

- **`probe`** runs `ffprobe -print_format json` with a 60 s timeout and parses the result into `MediaProbe`: container, duration, bitrate, streams (with HDR10/HLG/Dolby Vision detection and bit depth), tags and chapters. Embedded cover art (mjpeg/png "video" streams) is not treated as video.
- **`identify`** turns a path (plus tags for music) into an `Identification`: `Movie {title, year}`, `Episode {show, season, episode, episode_end, title}`, `Track {artist, album, disc, track, title, …}` or `Video`. File and folder names are parsed by [`hunch`](https://crates.io/crates/hunch), a Rust port of guessit. For music, tags win over the `Artist/Album/NN - Title` folder layout.
- **`subtitles`** finds sidecar subtitles (`Movie.en.forced.srt`, `Movie.sv.ass`, …) with their language and forced flag.
- **`thumbnail`** extracts a representative frame with `ffmpeg -vf thumbnail,scale`.
- **`tools`** finds `ffmpeg`/`ffprobe` in this order: `KINORA_FFMPEG_DIR`, the executable's folder, then `PATH`.

### `kinora-library`

This crate turns folders into database rows.

- **`scan_library`** works in these steps:
  1. Walk each folder, skipping hidden folders, NAS housekeeping folders (`@eaDir`, `#recycle`, …) and sample files.
  2. Compare every file with its database row by path, size and mtime.
  3. Probe new or changed files with up to 4 concurrent ffprobe processes.
  4. Upsert them, place newly found files in the item hierarchy, mark vanished files as missing (restoring them if they reappear), and prune empty items.
  5. Optionally extract thumbnails.

  If a folder cannot be reached at all (an unplugged drive), its files are marked missing instead of deleted. Watch state survives a drive being offline.
- **Scans report progress** through a callback (`ScanEvent::Started/Progress/Finished`) and can be cancelled with an `AtomicBool`.
- **`LibraryWatcher`** wraps `notify-debouncer-full`. After 5 s of quiet it reports which libraries changed, and the app rescans them. Only local paths are watched; network shares will get periodic rescans instead (phase 5).

### `kinora-playback`

This crate wraps libmpv through the `libmpv2` crate.

- **`PlayerConfig`** turns `AppSettings` into mpv options: hwdec, cache, subtitle style, volume limit, screenshot folder, reconnect options for streams, and the video surface. The surface is mpv's own window (default), an embedded native window handle (Windows, experimental), or `vo=null` for tests.
- **`Player`** owns the mpv handle and one event thread.
  - The event thread reads events with the raw C API (`mpv_wait_event`), because the safe wrapper turns `END_FILE` errors into a bare `Err` and loses the reason.
  - It observes the properties the UI needs and keeps a `PlaybackSnapshot`, which it sends as `PlayerEvent::State` at most every 100 ms. It also sends `FileLoaded`, `Ended {reason, position, duration, error}` and `Shutdown`.
  - Commands are methods (`load`, `seek_to`, `set_audio_track`, `cycle_ab_loop`, `screenshot`, …) that validate their input before calling mpv.
- **mpv needs `LC_NUMERIC=C`.** The Tauri layer sets it before the player is created.

### `src-tauri`

This is the desktop app. It contains no business logic.

- **`lib.rs`** sets up paths, logging and the dialog plugin, then opens the database. It allows the data folder in the asset-protocol scope at run time, so thumbnails can be shown with `convertFileSrc`. It starts the folder watcher (and a startup scan if enabled), and opens a file given on the command line.
- **`PlaybackService`** creates the `Player` lazily. When a file is opened it:
  1. canonicalises the location
  2. looks up the resume point; it resumes only between the resume threshold and the watched threshold
  3. restores the audio track, subtitle track and delays
  4. starts a history entry
  5. saves the position every 10 s

  When playback ends, it marks the entry completed (on EOF, or past the watched threshold) and either clears or saves the resume point. A `Player` is never dropped while the service lock is held, because its event thread may be waiting on that lock.
- **`LibraryService`** runs one scan per library at a time. A request for a library that is already scanning is queued and runs once afterwards. Scans emit `library://scan`, and changes emit `library://changed`.
- **`commands/`** contains about 30 `#[tauri::command]` functions. Errors are serialised as `{kind, message}`, where `kind` is `not_found`, `invalid`, `playback` or `internal`.

## Frontend

```
src/
  App.tsx              hash router (the app is served from a custom protocol, no server fallback)
  layouts/AppLayout    sidebar + page + now-playing bar; connects stores to backend events
  pages/               Home, Library (movies/tv/music), ItemDetail, Player, Network, Settings, Planned
  components/          ui.tsx (buttons, inputs, empty states), Media (artwork, cards, grids, rows),
                       PlayerControls, SeekBar, Popover, Dialog, Toasts, Sidebar, NowPlayingBar
  stores/              zustand: player, settings, libraries, scans, toasts
  services/backend.ts  typed wrappers over invoke(); falls back to services/mock.ts outside Tauri
  lib/                 pure helpers (formatting, shortcuts, item presentation), unit-tested
  types/api.ts         TypeScript mirrors of the Rust command types
```

- **State flows one way.** The Rust side is the source of truth. Stores fetch with commands and update from events (`player://state`, `player://ended`, `player://error`, `library://scan`, `library://changed`). Views reload when the scan store's `revision` changes or when playback starts or stops.
- **The mock backend** (`services/mock.ts` and `mockLibrary.ts`) implements the same commands in memory, with a simulated player and an invented sample catalogue. It powers `npm run dev` in a plain browser, the Vitest tests, and the screenshot checks.
- **Visual identity** comes from CSS variables (`--k-*`) mapped into Tailwind 4 with `@theme inline`. The default is a dark theme, with a light variant. The accent is a warm orange→coral gradient. Items without artwork get a generated title card whose colour is derived from the title, so a library without metadata still looks deliberate.

## Threads and async

| Where | What runs |
| --- | --- |
| Tauri main thread | Window and event loop |
| Tokio runtime (Tauri's) | Commands, database queries, scans, ffprobe subprocesses |
| mpv event thread (one per `Player`) | Blocks in `mpv_wait_event`, updates the snapshot, calls the event sink |
| notify thread | Filesystem events, debounced into library ids |

mpv's own threads (decoding, rendering, audio output) are managed by libmpv.

## Security model (today)

- The webview's CSP allows only the app's own origin, `asset:`, Tauri IPC and `data:`/`blob:` images.
- The asset protocol can read only the Kinora data folder, which is where thumbnails and artwork live. It cannot read your media folders.
- Capabilities grant only the core API, window fullscreen control and the open/save dialogs.
- No network listener exists yet. The media server (phase 6) will listen on localhost only by default, and will require authentication before it can be exposed to the network.
- The TMDB API key is currently stored in the settings table. It is planned to move to the OS keychain together with network-share credentials (phase 5).
