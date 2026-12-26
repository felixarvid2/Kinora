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
│   PlaybackService   owns the Player and the queue, saves resume points/history  │
│   LibraryService    runs scans in the background, owns the folder watcher       │
│   MetadataService   matches items online after scans (kinora-metadata)          │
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

`kinora-metadata` sits beside `kinora-library`: it reads match targets from `kinora-db`, talks to TMDB, TVmaze, MusicBrainz and the Cover Art Archive over HTTPS, and writes metadata and artwork back.

`kinora-network` is used by the app beside the library: an SMB2/3 client (pure-Rust `smb2`) with one session per saved location, a WebDAV client (`reqwest`), DLNA/UPnP discovery and browsing (`dlna`, used by the app's `MediaServers` service; files play by URL, without the proxy; its XML is read within fixed caps, [TD-24](TECHNICAL_DECISIONS.md#td-24-dlna-answers)), the OS keychain for passwords, and a stream proxy on `127.0.0.1` that serves share files to mpv and ffprobe with range requests ([TD-12](TECHNICAL_DECISIONS.md#td-12-network-sources)).

`kinora-server` is a second binary over the same database: an `axum` REST API with accounts and sessions, per-user state through `Database::for_user`, direct play and HLS transcoding ([TD-14](TECHNICAL_DECISIONS.md#td-14-media-server-phase-6-first-part-built)). The desktop app is also its client: `src-tauri/src/remote.rs` signs in with `kinora-network::ServerClient`, keeps the token in the keychain, caches posters, and plays the server's stream URLs through mpv with an `Authorization` header set for that file only; progress is posted back from the same places that save local resume points. The client treats the server's answers as untrusted: it follows no redirects and keeps an answer only within the value, string and nesting caps, with a shortened error text ([TD-32](TECHNICAL_DECISIONS.md#td-32-answers-from-a-kinora-server)).

`kinora-plugins` is the WebAssembly plugin host: manifests and permissions, and wasmtime running components with only Kinora's own `host` interface linked (no WASI), a fresh instance per call with fuel, memory and request limits ([TD-13](TECHNICAL_DECISIONS.md#td-13-plugins-phase-7-first-part-built)). The app's `PluginService` (`src-tauri/src/plugins.rs`) installs plugins into `plugins/<id>/`, loads the enabled ones at start and asks metadata plugins during "Fix match".

## Crates

### `kinora-core`

This crate holds what every other crate needs and has no I/O beyond the filesystem.

- **`AppPaths`** decides where the data folder is (OS default or `KINORA_DATA_DIR`) and where its sub-folders are: the database, `cache/thumbnails`, `cache/artwork`, `logs`, `screenshots`, `backups` and `plugins`.
- **`AppSettings`** holds the typed settings, split into sections (`interface`, `playback`, `library`, `metadata`, `subtitles`). It validates values and serialises each section independently, so a corrupt section falls back to defaults without losing the others.
- **`MediaKind` / `LibraryKind`** decide which file extensions each library type accepts.
- **`logging`** sends logs to stderr and to a daily rolling file in `logs/`.
- **`m3u`** parses and writes extended M3U/M3U8 playlists (relative paths, `file://` URLs, URLs, `#EXTINF`).

### `kinora-db`

This crate is the only one that writes SQL. It wraps a `sqlx::SqlitePool` behind a `Database` type whose methods are grouped by area:

| Module | Responsibility |
| --- | --- |
| `settings.rs` | Load and save settings (one JSON document per section) |
| `libraries.rs` | Libraries and their folders |
| `media.rs` | Files, streams and subtitles found by scans. Places files in the item hierarchy and prunes empty items. Watched and favourite state, artwork |
| `browse.rs` | Read models for the UI: `ItemSummary` lists with filters, sorting and FTS search, `ItemDetail`, next up, manual edits |
| `metadata.rs` | Match targets and status, applying provider metadata (respecting `locked_fields`), the provider response cache, selected artwork |
| `queue.rs` | What gets queued when an item is played: the rest of a show, an album, an artist's albums, in play order |
| `lists.rs` | Collections and playlists. Smart ones store an `ItemQuery` and are evaluated when read |
| `search.rs` | Search across libraries, ranked with FTS5 `bm25` (title above original title above overview): a page per kind and the total for each kind |
| `playback.rs` | Resume points and watch history |
| `backup.rs` | `VACUUM INTO` backups and verification |

Connection setup:

- WAL journal, `synchronous=NORMAL`, foreign keys on, a 5 s busy timeout, up to 8 connections.
- Write transactions start with `BEGIN IMMEDIATE` (`Database::write_tx`). A deferred transaction that reads first and then writes fails at once with `SQLITE_BUSY` when another connection has committed in between, and the busy timeout cannot help in that case. This was found when two library scans ran at the same time.
- Migrations are embedded (`sqlx::migrate!`) and run at open.

The schema is described in [DATABASE_SCHEMA.md](DATABASE_SCHEMA.md).

### `kinora-media`

This crate has no database access. It works on single files.

- **`probe`** runs `ffprobe -print_format json` with a 60 s timeout and parses the result into `MediaProbe`: container, duration, bitrate, streams (with HDR10/HLG/Dolby Vision detection and bit depth), tags and chapters. Embedded cover art (a "video" stream with `attached_pic`, or the mjpeg/png codecs) is not treated as video. A hostile answer is read within fixed caps: at most 128 streams, 64 tags per object and 32 side-data blocks, chapters are counted without being kept, and negative or absurd numbers are ignored ([TD-25](TECHNICAL_DECISIONS.md#td-25-ffprobe-answers)).
- **`identify`** turns a path (plus tags for music) into an `Identification`: `Movie {title, year}`, `Episode {show, season, episode, episode_end, title}`, `Track {artist, album, disc, track, title, …}` or `Video`. File and folder names are parsed by [`hunch`](https://crates.io/crates/hunch), a Rust port of guessit, on at most 4 096 bytes of the path; the year comes from the last `(year)` in the path and a year in a title stays in it. For music, tags win over the `Artist/Album/NN - Title` folder layout.
- **`subtitles`** finds sidecar subtitles (`Movie.en.forced.srt`, `Movie.sv.ass`, …) with their language and forced flag: at most 32 per video, from the first 1 000 subtitle files looked at ([TD-22](TECHNICAL_DECISIONS.md#td-22-subtitle-discovery)).
- **`thumbnail`** extracts a representative frame with `ffmpeg -vf thumbnail,scale`.
- **`tools`** finds `ffmpeg`/`ffprobe` in this order: `KINORA_FFMPEG_DIR`, the executable's folder, then `PATH`.

### `kinora-library`

This crate turns folders into database rows.

- **`scan_library`** works in these steps:
  1. Walk each folder, skipping hidden folders, NAS housekeeping folders (`@eaDir`, `#recycle`, …) and sample files.
  2. Compare every file with its database row by path, size and mtime.
  3. Probe new or changed files with up to 4 concurrent ffprobe processes.
  4. Upsert them, place newly found files in the item hierarchy, mark vanished files as missing (restoring them if they reappear), and prune empty items.
  5. Copy artwork stored next to the media (`artwork.rs`: `poster.jpg`, `folder.jpg`, `cover.jpg`, `fanart.jpg`, `<file>-poster.jpg`, `seasonNN-poster.jpg`, …) into `cache/artwork/local`, again only when the file changed. A folder holding several movies, and a library root, are never treated as one item's folder.
  6. Optionally extract thumbnails for videos that still have none.

  If a folder cannot be reached at all (an unplugged drive), its files are marked missing instead of deleted. Watch state survives a drive being offline.
- **Folders on network shares** (`smb://…`, or `http(s)://…` inside a saved WebDAV location) are walked through `ScanOptions.remote`, a `RemoteFs` the app provides (`NetworkFs` from `kinora-network`). ffprobe and ffmpeg read media through the stream proxy, and `remote.rs` copies NFO, image and subtitle files into a local mirror, so steps 5–6 and NFO reading work unchanged ([TD-12](TECHNICAL_DECISIONS.md#td-12-network-sources)). An offline share is handled like an unplugged drive.
- **Scans report progress** through a callback (`ScanEvent::Started/Progress/Finished`) and can be cancelled with an `AtomicBool`.
- **`LibraryWatcher`** wraps `notify-debouncer-full`. After 5 s of quiet it reports which libraries changed, and the app rescans them. Only local paths are watched; libraries with folders on network shares are rescanned on a schedule instead.

### `kinora-metadata`

This crate finds online metadata for library items. It never runs unless "online lookups" is on in Settings → Metadata.

- **`Http`** is one `reqwest` client with a per-provider rate limiter (TMDB 60 ms, TVmaze 550 ms, MusicBrainz 1.1 s, other image hosts such as the Cover Art Archive 250 ms between requests), shared by every run so that two libraries matching at once still respect the limits. Responses are cached in `metadata_cache` (7 days for searches, 14 for details); empty results are not cached, so an item added to a provider later is found on the next run. API keys are redacted from logs.
- **Providers**: `tmdb.rs` (movies and TV; a v3 key in the query or a v4 token as a bearer header), `tvmaze.rs` (TV without a key, including episode titles), `musicbrainz.rs` (release groups, with covers from the Cover Art Archive). Their answers are untrusted: at most 100 credits, 20 genres, 100 search results and 4 096 characters per field are kept, and an answer that cannot be read is `Parse` ([TD-26](TECHNICAL_DECISIONS.md#td-26-provider-answers)).
- **An unreadable answer** (malformed JSON, a wrong result list, details without an id, or a server error) leaves the item `unmatched` and un-attempted (`mark_unreadable_answer`), so the next run tries again, and never `failed`; a manual match is kept.
- **`normalize.rs`** scores candidates by title similarity (whole-word prefix matches count, so "Heat" does not match "Heathers", and an apostrophe is dropped, so "Schindlers List" matches "Schindler's List") and year distance; only a candidate above the threshold is applied automatically.
- **`Matcher`** matches a library's pending items, applies details to an item and its children (seasons and episodes get their own titles, overviews and artwork), and offers `search` / `apply_candidate` (fix match, stored as `manual` so automatic runs leave it alone) and `refresh_item`.
- **`artwork.rs`** downloads images into `cache/artwork`, skipping an image whose URL has not changed. Local and user-chosen artwork is never replaced.

### `kinora-playback`

This crate wraps libmpv through the `libmpv2` crate.

- **`PlayerConfig`** turns `AppSettings` into mpv options: hwdec, cache, subtitle style, volume limit, screenshot folder, reconnect options for streams, and the video surface. The surface is mpv's own window (default), an embedded native window handle (experimental: the main window on Windows; under X11 a child window that `src-tauri/src/video_area.rs` keeps over the Now playing page's video area), a GTK overlay using the libmpv render API on Wayland, or `vo=null` for tests.
- **`Player`** owns the mpv handle and one event thread.
  - The event thread reads events with the raw C API (`mpv_wait_event`), because the safe wrapper turns `END_FILE` errors into a bare `Err` and loses the reason.
  - It observes the properties the UI needs and keeps a `PlaybackSnapshot`, which it sends as `PlayerEvent::State` at most every 100 ms. It also sends `FileLoaded`, `Ended {reason, position, duration, error}` and `Shutdown`.
  - Commands are methods (`load`, `seek_to`, `set_audio_track`, `cycle_ab_loop`, `screenshot`, …) that validate their input before calling mpv.
  - The event thread follows a frame step to its pause (`follow_step`): older mpv (0.37) forgets one asked for during a seek or an audio track change, and would play on.
- **`Queue`** is pure bookkeeping (entries, current index, repeat mode): advance after end of file, skip, jump, play next, append, remove, move and shuffle the upcoming entries. Kinora loads one file at a time and advances itself instead of handing mpv a playlist, so resume points and history stay per entry.
- **mpv needs `LC_NUMERIC=C`.** The Tauri layer sets it before the player is created.
- **`gpu-context` is set explicitly** (`wayland` or `x11egl`, from the session). Letting mpv probe it made it try DRM and close file descriptor 0 several times on teardown, which closed the app's X11 connection and ended the process. See [TD-2](TECHNICAL_DECISIONS.md#td-2-playback-engine-libmpv-through-libmpv2).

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
- **The queue** lives in `PlaybackService`. Playing an episode, a track or a playlist replaces it; when mpv reports end of file (and only then) the next entry is opened. Changes are sent as `player://queue`.
- **`MetadataService`** runs one matching run per library at a time, after each successful scan when online lookups are on, and on request. It emits `library://metadata` (progress, finished, failed).
- **`LibraryService`** runs one scan per library at a time. A request for a library that is already scanning is queued and runs once afterwards. Scans emit `library://scan`, and changes emit `library://changed`.
- **Restoring a backup** is staged: the chosen file is checked and copied to `library.db.restore`, and `AppState::initialise` swaps it in before the database is opened at the next start (the previous database and its WAL files go to `backups/library-before-restore-<time>.db`).
- **`commands/`** contains about 60 `#[tauri::command]` functions. Errors are serialised as `{kind, message}`, where `kind` is `not_found`, `invalid`, `playback` or `internal`.

### Android

`src-tauri/gen/android` is the Gradle project and `src-tauri/src/android.rs` the
Rust side of it. `MainActivity` puts a `SurfaceView` under the WebView and hands
it to mpv, `PlaybackService` holds the media session and the notification,
`Bridge` takes requests from Rust and sends events back as JSON, and `Secrets`
encrypts passwords with the phone's keystore. `device.rs` lists folders for the
app's own file picker. See [TD-42](TECHNICAL_DECISIONS.md#td-42-android).

## Frontend

```
src/
  App.tsx              hash router (the app is served from a custom protocol, no server fallback)
  layouts/AppLayout    sidebar + page + now-playing bar; connects stores to backend events
  pages/               Home, Library (movies/tv/music), ItemDetail, Search, Collections, Playlists,
                       Player, Network, RemoteServer, Downloads, Plugins, Settings
  components/          ui.tsx (buttons, inputs, empty states), Media (artwork, cards, grids, rows),
                       Lists (rules editor, add-to menu), PlayerControls (incl. the queue menu),
                       SeekBar, Popover, Dialog, Toasts, Sidebar (with the search box), NowPlayingBar
  stores/              zustand: player (incl. queue), settings, libraries, scans, metadata, toasts
  services/backend.ts  typed wrappers over invoke(); falls back to services/mock.ts outside Tauri
  lib/                 pure helpers (formatting, shortcuts, item presentation), unit-tested
  types/api.ts         TypeScript mirrors of the Rust command types
```

- **State flows one way.** The Rust side is the source of truth. Stores fetch with commands and update from events (`player://state`, `player://ended`, `player://error`, `player://queue`, `library://scan`, `library://changed`, `library://metadata`). Views reload when the scan store's `revision` changes or when playback starts or stops.
- **The mock backend** (`services/mock.ts`, `mockLibrary.ts` and `mockLists.ts`) implements the same commands in memory, with a simulated player and an invented sample catalogue. It powers `npm run dev` in a plain browser, the Vitest tests, and the screenshot checks.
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

- The webview's CSP allows only the app's own origin, `asset:`, Tauri IPC and `data:`/`blob:` images, plus images from the metadata providers' image hosts (`image.tmdb.org`, `static.tvmaze.com`, `coverartarchive.org`, `*.archive.org`), which the fix-match dialog shows as thumbnails. Posters used in the library are downloaded and served from the data folder.
- The asset protocol can read only the Kinora data folder, which is where thumbnails and artwork live. It cannot read your media folders.
- Capabilities grant only the core API, window fullscreen control and the open/save dialogs.
- Outgoing requests go only to the metadata providers, only when online lookups are on, and with an identifying User-Agent.
- The only listeners are the network stream proxy and the server stream proxy (which adds a Kinora server's token for the player, so mpv never holds it). Each binds to `127.0.0.1` on a random port, drops connections from other addresses, and serves only URLs that carry a 128-bit secret created at start-up, so other users and programs on the machine cannot use them. The media server (`kinora-server`, a separate binary) listens on localhost only by default, needs a session token for everything but its health check and sign-in, and refuses to listen beyond the computer until `--allow-lan` is given and an administrator with a password exists; it limits connections and header time and answers only to host names a web page cannot point at it (DNS rebinding).
- Network-share passwords are stored in the OS keychain (`keyring`); the `network_sources` row only names the entry, and the UI never receives it. The TMDB API key is still stored in the settings table; moving it to the keychain is planned.
