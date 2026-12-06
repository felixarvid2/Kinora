# Technical decisions

Each decision records its context, the options that were considered, what was chosen and why, and what would make us revisit it. Decisions marked **(planned)** are about phases that have not started. They describe the current intent and will be confirmed or revised when the work begins.

## TD-1 Application shell: Tauri 2

**Context.** The app needs to run on Windows, macOS and Linux. Its core must also work without a UI, for the headless server. It needs a modern, customisable interface.

| Option | For | Against |
| --- | --- | --- |
| **Tauri 2** (Rust + system webview) | Small binaries; Rust core shared with the server; capability-based permissions; mature plugin set (dialog, updater, …) | The webview cannot draw native video directly (see TD-3); three different webviews to test (WebView2, WKWebView, WebKitGTK) |
| Electron | Same Chromium everywhere | ~100 MB per install; Node.js core cannot be reused by a Rust server; no advantage for native video |
| Qt (QML) with Rust bindings | Native video surfaces are easy (mpv has a QML example) | Rust bindings are less mature; LGPL/commercial licensing; slower UI iteration |
| egui / iced (pure Rust) | One language, direct GPU access | Rich library UIs (grids, text layout, accessibility) are much more work |

**Choice.** Tauri 2 (crate 2.13), with a React frontend. The deciding factor is the shared Rust core: `kinora-core`, `-db`, `-media`, `-library` and `-playback` do not depend on Tauri, so a server binary can link them unchanged.

**Revisit if** embedding video in the webview window (TD-3) proves impossible on one platform and the separate window is unacceptable to users.

## TD-2 Playback engine: libmpv through `libmpv2`

**Context.** The spec forbids writing our own decoder. The engine must play nearly every format, support hardware decoding, subtitles (including ASS), chapters, multiple audio tracks and network streams, and be scriptable.

| Option | Notes |
| --- | --- |
| **libmpv** | The full mpv player as a library: FFmpeg demuxing and decoding, libass subtitles, every hwdec API, a property/command/event interface, a render API for embedding. Used by many front-ends. |
| libVLC | Comparable format support. The API is more callback-heavy, and embedding is also platform-specific. LGPL. |
| GStreamer | Very flexible pipelines, but format coverage depends on which plugin sets are installed. Subtitle rendering and edge cases are weaker for a "play anything" goal. |
| FFmpeg + our own renderer | This is in effect writing a player; ruled out by the spec. |

**Choice.** libmpv, through the [`libmpv2`](https://crates.io/crates/libmpv2) crate (7.0) and `libmpv2-sys` (4.0). The wrapper handles options, properties and commands. Events are read through the raw C API (`mpv_wait_event` in `kinora-playback/src/events.rs`), because the safe `wait_event` converts an `END_FILE` with an error into a bare `Err` and loses the end reason. We need that reason to tell "finished" from "failed", and a real-app test showed that an audio-output warning was misreported as a failed file. Ubuntu 24.04 ships mpv 0.37 (client API 2.2). Kinora uses no API newer than that.

Implementation notes:

- mpv requires `LC_NUMERIC=C` before `mpv_create`, or option parsing breaks in locales that use a decimal comma. The app sets it.
- Resume uses the `start` option, set per file and cleared after `FILE_LOADED`, so later files do not inherit it.
- In mpv's own window, `q`/`Q`/close are rebound to `stop`, so closing the video window stops playback without destroying the player.
- **`gpu-context` and the output lists are set explicitly.** With mpv's auto-probing, playing a second file in the real app ended the process with exit code 1. gdb, strace and mpv's log showed the chain: mpv probed the DRM context, whose teardown called `close(0)` several times; a later X11 connection had been given descriptor 0 and was closed underneath GTK, whose X I/O error handler then called `exit(1)`. Kinora now sets `gpu-context` from the session (`wayland` when `WAYLAND_DISPLAY` is set, otherwise `x11egl`), gives `vo` a list without DRM/SDL fallbacks (`gpu,gpu-next,vdpau,wlshm,xv,dmabuf-wayland,vaapi,x11,null`) and `ao` a per-OS list without SDL (`pipewire,pulse,alsa,null` on Linux). The real-app test plays several files in a row to guard against a regression.
- **The queue is Kinora's, not mpv's playlist.** Kinora loads one file at a time and opens the next entry only when mpv reports end of file (`EndReason::Eof`), never after a stop or an error. Each entry then gets its own resume handling and history row, items can be added from anywhere, and the queue survives mpv being recreated.
- `ytdl=no`: Kinora does not shell out to yt-dlp. URL support is limited to what FFmpeg and mpv open natively (HTTP, HLS, DASH, …).

## TD-3 Video surface

**Context.** A Tauri window is a webview. libmpv can draw:

- (a) into its **own native window**
- (b) into an **existing native window** whose handle is passed as `wid`
- (c) through the **render API** into an OpenGL or software target that the host composes

The webview itself cannot host a native video surface. Options (b) and (c) mean putting a native surface behind or above the webview and keeping them in sync.

| Platform | (a) own window | (b) `wid` child window | (c) render API |
| --- | --- | --- | --- |
| Windows | Works | mpv supports `wid` with an HWND. Kinora creates a child HWND (`embedded_surface` in `src-tauri/src/playback.rs`) | Possible with a GL context in a child window |
| Linux X11 | Works | Supported for X11 window ids | GtkGLArea in a GtkOverlay under a transparent webview |
| Linux Wayland | Works | **Not supported** by mpv on Wayland | Same as X11 (GLArea) |
| macOS | Works | Limited | NSOpenGLView/CAOpenGLLayer below the WKWebView |

**Choice.**

- **Default: (a) on every platform** (`video_surface = "window"`). It always works, and it is what the real-app tests exercise.
- **Experimental: (b) on Windows** (`video_surface = "embedded"`). It compiles (cross-checked for `x86_64-pc-windows-gnu`) but has not been run on Windows hardware, so the settings screen labels it experimental.
- **Planned: (c)** as the long-term embedded path for Linux and macOS (phase 8). The render API is the only route that also works on Wayland.

**Revisit** when Tauri exposes a supported way to compose native layers with the webview.

## TD-4 FFmpeg as subprocesses

**Context.** Library scans need stream information and thumbnails. The server will need transcoding.

| Option | For | Against |
| --- | --- | --- |
| **`ffprobe` / `ffmpeg` executables** | No build-time FFmpeg dependency; a crash or hang in a broken file cannot take down the app (timeouts kill the process); licences stay at arm's length; JSON output is stable | Process start-up cost (~20–50 ms per file); FFmpeg must be installed or bundled |
| `ffmpeg-next` / `rsmpeg` bindings | Faster per file | Must match the system FFmpeg version at build time; a decoder crash crashes Kinora; harder cross-compiling |

**Choice.** Subprocesses via `tokio::process`, with a 60 s timeout per probe and 4 probes in parallel during scans. Incremental scans (by size and mtime) mean a file is probed once. Thumbnails use `ffmpeg -ss <t> -i file -vf thumbnail=50,scale=W:-2 -frames:v 1`, which picks a representative frame instead of a black one.

## TD-5 Database: SQLite with sqlx

**Context.** The app is local-first, has a single user today and a few users once the server exists. The database must be easy to back up and must be shareable with the headless server.

**Choice.** SQLite via **sqlx 0.9**:

- **No ORM.** We use runtime-checked queries. Compile-time `query!` macros would need a database at build time, which complicates contributor setup and CI. Dynamic SQL is wrapped in `sqlx::AssertSqlSafe` only where the parts are built in code, never from user input. User values are always bound.
- **WAL mode, foreign keys and a 5 s busy timeout.** Write transactions use `BEGIN IMMEDIATE`; see ARCHITECTURE.md for the failure this prevents and the test that reproduces it.
- **FTS5** (`unicode61 remove_diacritics 2`) for search, kept in sync with triggers. Searching for "amelie" finds "Amélie".
- **Embedded migrations**, applied at start. Backups use `VACUUM INTO`, which produces a consistent copy while the app runs.
- **Resume points are keyed by location** (a canonical path or URL), with an optional file id. Files that were never indexed can still resume.

Alternatives considered:

- **rusqlite:** synchronous; would need `spawn_blocking` everywhere.
- **Diesel:** heavy macros, and its async support is separate.
- **SeaORM:** an ORM layer we don't need.
- **PostgreSQL:** wrong for a desktop app.

## TD-6 Identifying files from names

**Context.** Before metadata providers exist (and when offline), names are all we have. Release-style names (`Show.Name.S02E05.1080p.WEB.x264-GRP.mkv`) are messy.

**Choice.** [`hunch`](https://crates.io/crates/hunch) 2.1 (MIT), a Rust port of guessit. Kinora adds:

- **Folder context.** hunch receives the path relative to the library folder, not just the file name, so folders such as `Movie (2019)/` or `Show/Season 2/` contribute the title, year and season. If no show title is found, the top folder is used.
- **Season default.** The season defaults to 1 for absolute-numbered episodes.
- **Multi-episode files.** `S01E01E02` produces `episode_end`.
- **Sample files are skipped.**
- **Music.** Tags (artist, album artist, album, track, disc) come before the `Artist/Album/NN - Title` folder layout.

Tests in `kinora-media/src/identify.rs` cover the common layouts.

## TD-7 Metadata providers

Research summary, checked again when the code was written (December 2026).

| Provider | Use | Access | Limits and terms |
| --- | --- | --- | --- |
| **TMDB** | Movies and TV: details, images, credits | Free API key for non-commercial use; **each user supplies their own key** (Settings → Metadata). Both a v3 key (sent as `api_key`) and a v4 read token (sent as `Authorization: Bearer`) work. | Attribution required: the notice *"This product uses the TMDB API but is not endorsed or certified by TMDB."* plus their logo, less prominent than Kinora's own branding. The notice is in Settings → About; **the logo is not added yet**. HTTP 429 and `Retry-After` are respected. |
| **TVmaze** | TV, without a key (and the only TV source until a TMDB key is set) | No key | About 20 calls per 10 seconds per IP; Kinora waits 550 ms between calls. Data is licensed CC BY-SA, so attribution is shown and cached data keeps the licence. |
| **MusicBrainz** | Albums (release groups) and artists | No key | **1 request per second** (Kinora waits 1.1 s), and a meaningful `User-Agent` with the app name, version and project URL (sent on every request). Core data is CC0. |
| **Cover Art Archive** | Album covers keyed by MusicBrainz release group | No key | Images belong to their copyright holders; used for personal libraries only. No stated limit; Kinora waits 250 ms between downloads. |

How it is built (`kinora-metadata`):

- One HTTP client with a rate limiter per provider, shared across every matching run and the fix-match dialog, so concurrent runs cannot exceed a provider's limit.
- Responses are cached in `metadata_cache` (7 days for searches, 14 for details). **Empty results are not cached**: otherwise a show added to a provider today would stay "not found" for a week. A manual refresh bypasses the cache.
- Matching runs in the background after each scan, only for items that are not matched yet (and, once they failed, only on request). A candidate is applied automatically only above a similarity threshold that combines title similarity (whole-word prefixes count) and year distance; everything else is left for "Fix match".
- A match the user picked is stored as `manual` and never replaced by an automatic run; fields the user edited (`locked_fields`) are never overwritten; a changed title keeps the old name as an alias so scans keep finding the item.
- Artwork is downloaded only when its URL changed; images next to the media (`local`) and user choices are never replaced.
- With the network off, a run stops at the first connection error and leaves the remaining items for next time; nothing blocks the UI.
- Every provider can be switched off, and `online_lookup = false` keeps Kinora fully offline.

## TD-8 Licensing

**Facts.**

- **mpv** is GPL-2.0-or-later by default. It can be built LGPL-2.1-or-later with `-Dgpl=false`, which drops some GPL-only parts.
- **FFmpeg** is LGPL-2.1-or-later unless built with `--enable-gpl` (needed, for example, for x264/x265). Most distributions build with GPL enabled.
- **Tauri, React, sqlx, hunch, notify** and the other dependencies are MIT, Apache-2.0 or similarly permissive.

**Choice.** Kinora is **GPL-3.0-or-later**. Dynamically linking a GPL libmpv makes the combined work GPL, and GPL-3.0 is compatible with GPL-2.0-or-later libraries and with Apache-2.0 dependencies. FFmpeg is only run as a separate program (TD-4), so it does not affect Kinora's licence. Bundles that ship FFmpeg binaries must still follow FFmpeg's licence terms, including providing source.

**LGPL route** (if a permissive licence is ever needed): build mpv with `-Dgpl=false` against an LGPL FFmpeg build, and keep FFmpeg as a subprocess.

## TD-9 Hardware decoding

mpv's `hwdec=auto-safe` (the default) tries only the hardware decoders that the mpv developers consider reliable on each platform: D3D11VA and NVDEC on Windows, VideoToolbox on macOS, VA-API and NVDEC on Linux. It falls back to software decoding when they fail. `auto` tries everything, including methods that are known to be buggy, and `no` disables hardware decoding.

Settings → Playback offers all three. The setting applies to the next file, and the active decoder appears in Now Playing → Picture (`hwdec-current`). We do not force a particular API: mpv's choice already accounts for driver quirks.

## TD-10 Frontend stack

- **React 19 + TypeScript (strict, `noUncheckedIndexedAccess`) + Vite 8.**
- **Tailwind 4** with CSS-variable tokens, so themes are swapped by changing variables, not classes.
- **zustand** for state: small and boilerplate-free.
- **react-router** with a **hash router.** Tauri serves the UI from a custom protocol with no server-side fallback, so path routes would 404 on reload.
- **lucide-react** icons.
- **An in-browser mock backend** implementing every command. UI work and tests need neither Rust nor libmpv, and screenshots can be taken with Playwright in a plain browser.
- **The real-app test** (`e2e/library.mjs`) uses tauri-driver and WebKitWebDriver on Linux, so the real webview, IPC, libmpv and SQLite are exercised together.

## TD-11 Watching folders

`notify-debouncer-full` 0.8 uses inotify, FSEvents or ReadDirectoryChangesW. Events are debounced for 5 s and mapped to library ids, and each affected library gets one incremental rescan. A rescan request during a running scan is queued and runs once afterwards.

Network shares do not deliver reliable change notifications, so folders on them are not watched. Libraries with such folders are rescanned every `library.network_rescan_minutes` (default 60, 0 turns it off), counted from the oldest folder scan or the last attempt, so an offline share is not retried every minute.

## TD-12 Network sources

- **Streams** (HTTP/HLS/DASH) play through mpv directly.
- **SMB: a native client, not OS mounts.** OS mounts (GVfs/KIO, mapped drives, Finder) need no code, but their paths differ between machines and between users, and a library stored with one machine's mount path breaks on the next. Kinora talks SMB2/3 itself with the pure-Rust [`smb2`](https://crates.io/crates/smb2) crate (MIT/Apache-2.0, no C dependencies, so it builds the same on all three platforms). The crate `kinora-network` wraps it: `SmbLocation` parses `smb://host[:port]/share/path` and `\\host\share\path` (user names, passwords, `.` and `..` in addresses are refused), and `SmbPool` keeps one session per saved source and reconnects once when a session drops.
- **Playback goes through a local proxy.** mpv's own SMB support depends on how mpv was built, and ffprobe has none on most systems. `StreamProxy` is a minimal HTTP/1.1 server bound to `127.0.0.1` on a random port. It answers `GET`/`HEAD` with range support (`206`, `416`), reads the share in 1 MiB steps with one step read ahead, and closes each connection after its response. Every URL carries a 128-bit random token made at start-up and compared in constant time; connections from non-loopback peers are dropped. So other programs and users on the machine cannot read shares through it, and nothing is reachable from the network.
- **Credentials** go to the OS keychain with the `keyring` crate (macOS Keychain, Windows Credential Manager, the Secret Service on Linux). `network_sources.credential_ref` only names the entry (`network-source-<random>`); passwords are never stored in SQLite and `SmbSource`'s `Debug` output hides them.
- **Tested** against Samba 4 started by `scripts/samba-test-server.sh` (port 4455, a throwaway user): listing, ranged reads, a wrong password reported as an authentication failure, and the proxy serving ranges to ffprobe while refusing a forged token (`crates/kinora-network/tests/samba.rs`, run when `KINORA_TEST_SMB` is set). The Linux Secret Service is tested with gnome-keyring in a private D-Bus session (`crates/kinora-network/tests/keychain.rs`, run when `KINORA_TEST_KEYCHAIN` is set), and the real-app test checks that the password ends up there and nowhere in the data folder. **Not yet tested:** a Windows share, the macOS Keychain and the Windows Credential Manager.
- **Resume keys.** History and resume points use the file's canonical `smb://host[:port]/share/path` address, not the proxy URL, whose port and token change on every start. `kinora-playback` takes the proxy URL as a separate `stream_url`, and its events keep reporting the address. An `smb://` address outside every saved location is passed to mpv unchanged (it plays only if mpv's FFmpeg has SMB support).
- **Libraries on shares.** A library folder may be an `smb://` address inside a saved location. The scanner reads it through the `RemoteFs` trait (`kinora-core`), implemented by `NetworkFs` in `kinora-network`: listings over SMB or WebDAV, ffprobe and ffmpeg (thumbnails) through the proxy. Media files stay on the share and are stored by address. NFO files (up to 4 MB), images and subtitles (up to 40 MB) beside them are copied to `cache/network/<folder id>/`, keeping their modification times, and copied again only when size or time change; files gone from the share leave the mirror. The NFO and artwork code then reads the mirror like a local folder, and mpv loads subtitles from it. When a share cannot be read (offline, wrong password, location removed), the scan marks its files missing and keeps items, metadata, watch state and the mirror, as for an unplugged disk.
- **WebDAV** uses the same pieces: `DavPool` lists folders with `PROPFIND` (Depth 1) and reads with ranged `GET` through `reqwest`, the proxy serves its files like SMB ones, and `NetworkFs` implements `RemoteFs` for both kinds, so libraries, mirrors and offline handling are shared. Addresses are kept unencoded (`https://nas/dav/Movies/Heat (1995)/Heat.mkv`) and encoded per request; addresses with credentials in them are refused. Only HTTP Basic authentication is supported (Digest is not), so `https://` is recommended; plain `http://` sends the password readable to anyone on the network. Redirects are not followed, so the password is never sent to another host. An `http(s)://` address outside every saved WebDAV location is handed to mpv unchanged, as before. Tested against WsgiDAV (`scripts/webdav-test-server.sh`, `crates/kinora-network/tests/webdav.rs`, run when `KINORA_TEST_DAV` is set) and in the real-app test; not yet against Nextcloud, Apache `mod_dav` or a NAS.
- **DLNA/UPnP** (`kinora-network::dlna`): the Network page searches for media servers with an SSDP `M-SEARCH` (multicast TTL 2, so it stays on the local network) the first time it opens in a run and when asked; servers found are kept in memory only. Folders are listed with ContentDirectory `Browse` (paged, at most 10 000 entries per folder) and files play by their HTTP URLs directly in mpv, with the server's title given to mpv (`LoadOptions.title`, mpv's `force-media-title`) so the player, history and Recent streams show it instead of `25.mkv`. Resume and history use the file URL, so they are lost if the server renumbers its files (minidlna keeps numbers while its database is kept). Everything a device on the network sends is treated as untrusted: answers are size-limited and time-limited, a discovery answer is used only if its description URL is on the address that answered, the control URL must be on the description's host, and file URLs must be on that host or on a private (local network) address; redirects are not followed and the system proxy is bypassed for these requests. DLNA folders are not offered as library folders: they are the server's own views (by folder, by genre, by date) without file names, NFO files or artwork beside the media, so the scanner's rules do not apply; for a library, use the same NAS over SMB or WebDAV. Tested against minidlna 1.3 (`scripts/dlna-test-server.sh`, `crates/kinora-network/tests/dlna.rs`, run when `KINORA_TEST_DLNA` is set) and in the real-app test; not yet against Gerbera, Plex, Jellyfin or a NAS's own server.

## TD-13 Plugins (planned, phase 7)

- **Format.** Plugins are WebAssembly components (WASI preview 2, WIT interfaces) run in **wasmtime**. They are sandboxed by default and have no ambient filesystem or network access.
- **Permissions** are declared in the manifest and granted by the user at install (`plugins.granted_permissions`). Examples: `network:api.example.com`, `library:read`, `metadata:provide`, `playback:control`. The host only links the imports a plugin was granted. Fuel or epoch limits stop runaway plugins.
- **First extension points:** metadata providers, subtitle sources, and library item actions.

## TD-14 Media server (phase 6, first part built)

- **Stack.** An `axum` HTTP API in the `kinora-server` binary (`crates/kinora-server`). It opens the same `library.db` as the desktop app (SQLite in WAL mode allows both at once), so a library scanned by the app is served without a second copy. It has no UI of its own yet; it runs headless and is managed from the command line (`add-user`, `set-password`, `delete-user`, `list-users`).
- **Network exposure.** It listens on `127.0.0.1:8686` by default. Any other address is refused unless `--allow-lan` is given **and** an administrator with a password exists (`check_bind`, unit-tested; the binary was also run to check both refusals). It does not speak HTTPS, so it is meant for a home network only and the port must not be forwarded to the internet; the startup log says so when it listens beyond the computer. There is no relay, no discovery broadcast and no telemetry.
- **Accounts.** Passwords are hashed with Argon2id (19 MiB, 2 passes, 1 lane, the OWASP minimum) as PHC strings, so parameters can be raised later. New passwords need at least 8 characters. The desktop app's local user (id 1) has no password and cannot sign in. Changing a password ends all of that account's sessions. Only administrators list, create and delete accounts, and an administrator cannot delete their own account.
- **Sessions.** Signing in returns a random 256-bit token; the `sessions` table keeps only its SHA-256 hash, so a copy of the database does not let anyone sign in. Tokens last 30 days, end sooner when unused for 14 days (`SESSION_IDLE_SECS`), and are accepted only in the `Authorization: Bearer` header, never in URLs (no tokens in logs or history). Signing out deletes the session.
- **Sign-in throttling.** Five failures within 15 minutes for one user name, or ten from one address (IPv6: one /64, which a single machine can rotate through), block further attempts for that name or from that address until the window ends (HTTP 429 with `Retry-After`). An attempt is counted as soon as it starts, before Argon2 runs, so a burst of parallel guesses gets no further than guesses one at a time. A success clears the name's failures but not the address's, so an account holder cannot wipe out guesses spread over other names by signing in themselves. Names longer than 64 characters are refused without work, and each throttle table holds at most 10 000 keys (beyond that, new names get 503 rather than evicting entries). Changing one's password is throttled the same way, by account name, so a stolen token cannot be used to guess the password. Someone on the network can still lock an account out for 15 minutes by guessing wrong; a per-address-only rule would let an attacker with many addresses guess freely, so the name rule stays. Unknown names cost the same Argon2 work as wrong passwords and get the same answer.
- **Argon2 concurrency.** Each check takes 19 MiB and a core. At most as many run at once as the machine has cores (1 to 8); a request waits up to 5 seconds for a turn and otherwise gets 503, so parallel sign-ins cannot exhaust the memory of a small home server.
- **Per-user state.** `Database::for_user` gives a handle that reads and writes watched flags, resume points, history, favourites, playlists and chosen versions for one account; the server builds one per request from the session. Every library is visible to every account (there are no per-library permissions yet).
- **Paths.** Non-administrators never see paths on the server's disk: library folders are left out and file and subtitle paths are reduced to file names.
- **Direct play.** `GET /api/items/{id}/stream` serves the item's file (the account's chosen version, else the best one) with HTTP ranges. Images are served only from the data folder's `cache/`; a path in the database that resolves elsewhere gives 404. A file on a saved SMB or WebDAV location is read through the same token-protected stream proxy the desktop app uses (`kinora-network::Shares`, started on first use): the request's range goes to the proxy and its status, length, range and type come back, and ffmpeg reads the proxy URL when such a file is transcoded. The share's password comes from the keychain of the user running the server, the same entry the desktop app saved, so the server must run as that user (on a headless machine without a keychain service, files on shares answer 502 with the reason). A refused login, an unreachable share or a file no saved location covers is a 502 with a message. Tested against the Samba and WsgiDAV test servers (`crates/kinora-server/tests/shares.rs`: the whole file, a range, HLS at 144p, no token, a wrong saved password).
- **HLS transcoding.** `POST /api/items/{id}/transcode` (`maxHeight`, `maxVideoKbps`, `start`) starts ffmpeg writing an HLS event playlist with 4-second MPEG-TS segments into `cache/transcode/<random session id>/` and answers once the first segment exists. Video is copied when it is 8-bit H.264 within the height and with no bitrate cap, otherwise encoded with libx264 (`veryfast`, CRF 23, a keyframe at every segment boundary) and scaled down (never above the source); audio is copied when it is AAC or MP3, otherwise encoded to stereo AAC. Playlist and segments are served only to the account that started the session, and only names of the form `index.m3u8`/`segNNNNN.ts`. A session ends when its owner deletes it, after 5 minutes without a request, or with the server (ffmpeg is killed with it); the folder is deleted. At most 2 sessions per account and `--max-transcodes` (default 2) in total run at once; more get 503. The segments keep the file's own timestamps (`-copyts`, mux delay 0), so a session started at `start` says where in the film it is. Seeking beyond what has been encoded needs a new session with `start` (the desktop app starts one; see "Streaming at a lower quality"). Hardware encoders and subtitles in the stream are not done yet. Tested with generated media (`crates/kinora-server/tests/transcode.rs`): a 720p clip encoded to 360p from 2 s in (the first segment's video starts at 2 s) and copied at 720p (checked with ffprobe on a fetched segment), FFmpeg's HLS client following the playlist with the Authorization header, ownership, file names, stop, limits and idle reaping.
- **Hardening.** Request bodies are limited to 64 KiB; responses carry `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer` and `Cache-Control: no-store`; no CORS headers are sent, so other web pages cannot call the API from a browser. The server runs its own accept loop on hyper (`serve_with`, `Limits`): a client has 15 seconds to send a request's headers (also while a kept-alive connection waits), a response must start within 60 seconds (a streamed body may then take as long as it needs), and at most 512 connections are open, 32 per address (IPv6: per /64); beyond that new connections are closed at once. Requests must name the server by an IP address, `localhost`, a name without dots or a name under `.local`, `.home.arpa`, `.lan` or `.internal`; other names need `--allow-host NAME`, which defeats DNS rebinding (a web page pointing a name it controls at the server). Transcode requests are range-checked (`maxHeight` 144 to 4320, `maxVideoKbps` 100 to 200 000) and never scale above the source.
- **Security review.** An independent review (a separate agent with no part in writing the code, December 2026) probed a running server and found two high, two medium and four low issues: parallel sign-ins could exhaust memory, the throttle could be raced (272 guesses got through one burst), the desktop app's token could leak through mpv to other hosts, and idle connections could make the server unreachable; plus a weak per-address throttle, an unthrottled password change, DNS rebinding and unchecked transcode parameters. All eight are fixed above and covered by tests; the review's own probes were run again afterwards (a burst now gets 5 answers of 401, then 429, with a peak of about 100 MB instead of 3 GB; a password-change burst 5 × 400 then 429; slow requests are closed). Since then: sign-ins unused for 14 days end; ffmpeg on the server reads a file on a share through a ticket URL that opens only that file and only while the session runs (`StreamProxy::ticket`), not the proxy's master URL, which other users of the computer could have read in the process list; and ffmpeg may open only the protocol its input needs (`file`, or `http,tcp` for the proxy) and no demuxer that opens other inputs named inside a file (HLS, DASH, concat, image sequences, filter graphs, RTP/RTSP/SDP), so a playlist posing as a film cannot make the server fetch other hosts (tested with a playlist naming a listener that is never contacted, and against WsgiDAV for tickets). Known and not fixed yet: deleting the last administrator while the server runs is not prevented (the server then refuses to start next time); one account can hold every transcode slot; 502 messages pass share names to non-administrators.

- **Tested** by `crates/kinora-server/tests/api.rs` over real HTTP (sign-in, identical answers for unknown names and wrong passwords, throttling, a burst of 30 parallel guesses, the password-change throttle, the header timeout, connection limits and the Host check, tokens stored hashed and refused in URLs, sign-out, per-user progress and watched state, the local user left alone, admin-only account management, password change ending sessions, paths hidden, ranges, images confined to the cache, oversized bodies) and `crates/kinora-db/tests/users.rs`.
- **The desktop app as a client.** Saved servers live in `remote_servers` (migration 0007): name, `http(s)://host[:port]`, user name and the name of a keychain entry. Signing in first checks `/api/health` (so a password is never sent to something that is not a Kinora server), then stores the token in the keychain; the password is not kept. The client (`kinora-network::kinora`) does not follow redirects and caps answer sizes. Browsing passes the server's item queries through; posters and backdrops are downloaded to `cache/remote/<server>/` (a name includes a hash of the server's image path, so a changed poster gets a new file; refetched after a week) and shown like local artwork. Playback records and resumes `{server}/api/items/{id}/stream`, but mpv opens a URL of a local proxy (`kinora-network::ServerProxy`) instead, which adds the token itself. mpv never holds the token: FFmpeg sends a header it was given to every host a redirect, an HLS playlist or a playlist file names, so a file in a server library that is really a playlist would send the token elsewhere. The proxy listens on `127.0.0.1` only, its URLs carry a random secret, it passes on only the item stream and HLS session files of a saved server, follows no redirects (they become 502) and passes back only status, type, length and range. Before playing, the server's resume points for the queued items are copied to the local database; while playing, progress is posted to the server every few seconds and when playback ends (finished marks it watched there). A refused token asks the user to sign in again; removing a server signs out on it, deletes the keychain entry and the cached images. Over plain `http://` the token crosses the network unencrypted, which the add dialog says. Tested in `src-tauri/src/remote.rs` against a real server started in the test, in `crates/kinora-network/tests/kinora_server.rs`, in `crates/kinora-network/tests/server_proxy.rs` (a redirect and a playlist naming another host: that host is never contacted and the token never reaches the player), and in the real-app E2E run.
- **Downloads (offline copies).** The Downloads page lists copies of server items kept in `downloads/<server>/<item>-<title>.<ext>` below the data folder (table `downloads`, migration 0008; the poster is copied beside it). A download fetches the item's direct-play stream into a `.part` file, records progress every half second, and on completion checks the byte count against the server's size and renames the file. Pausing aborts the transfer; resuming asks for `Range: bytes=<have>-` and appends when the server answers 206 (from the start otherwise). Downloads cut off by quitting the app are marked paused at the next start. A finished copy plays as a local file; before it plays, the server's resume point is copied in if the server answers within 3 seconds, and progress for the copy is posted to the server like progress for a stream (failures only logged). Removing a server deletes its downloads. **Smaller copies** (1080p, 720p or 480p) ask the server for an HLS session at that height; the app fetches the playlist and its segments itself, with the token in the header (so the token never appears on a command line, where other users of the computer could read it), and pipes the MPEG-TS segments into a local ffmpeg that remuxes them into MP4 (`-c copy`, `+faststart`). Segment names are checked before they are requested; progress is the encoded duration against the item's running time; the server session is ended when the copy finishes or fails; a paused smaller copy starts over when resumed. Tested against a real server in `src-tauri/src/downloads.rs` (a generated 720p clip downloaded as a 240p MP4 with audio and its full length, the server session ended) (whole file, resume proven by a marked prefix that survives, pause, offline progress and resume point, removal) and in the real-app E2E run (download through the panel's menu, the Downloads page, play the copy, remove it, then a 480p copy checked with ffprobe).
- **Streaming at a lower quality.** Each saved server has a streaming quality (original, 1080p, 720p or 480p; `remote_servers.stream_max_height`, migration 0010, chosen on the server's page). With a height set, playing an item asks the server for an HLS session at that height starting at the local resume point, and mpv opens the session's playlist through the local proxy. The server keeps the file's own timestamps (`-copyts`, with the MPEG-TS mux delay at 0), and the player is told not to rebase them (`rebase-start-time=no`, `LoadOptions::absolute_time`), so the position is film time: resume points and progress sent to the server stay right although the stream began part-way through. A stream copied rather than encoded starts at the keyframe before the resume point, so a few seconds early. The length shown is the item's running time from the server (`LoadOptions::duration`), not the part encoded so far. The app ends the previous session on the server when the next item starts (each account may run two). A seek before the point the session started at, or past what it has encoded so far (less 4 s, as the last segment may still be being written; mpv's own `duration` is the encoded length), starts a new session at the target instead (`PlaybackService::seek`): the same file is reopened there with the current track choices, delays and pause state, and the reload counts as the same play, so it adds no history entry and saves no end. Seeks made with mpv's own keys in a separate player window bypass this and stay within the encoded part. Tested by `crates/kinora-playback/tests/mpv_playback.rs` (a stream started 3 s in reports film time, the known length and its own 3 s; the next file counts from 0 again), `src-tauri/src/downloads.rs` (against a real server: the session is started at the resume point, its playlist served through the proxy, the previous session ended, back to the original file) and in the real-app E2E run (480p chosen in the UI, the film streams at 480 lines from 5.7 s, its resume point being 5.5 s, with its 8 s length; a seek to 1 s restarts it there, still at 480 lines, with no new history entry).
- **Playing now.** The server keeps, per sign-in session, the item a device last reported progress for, its position and length; an entry ends when the item is reported finished or after 90 seconds without a report (players report every few seconds while playing). `GET /api/playing` lists them for administrators only, with the account, the device's client name, the item's title and whether the server is transcoding it for that account; the app shows the list as "Playing now" on the server's page, refreshed every 10 seconds, when the signed-in account is an administrator there (others get 403 and see nothing). Kept in memory, so a restart clears it. Tested in `crates/kinora-server/tests/api.rs` (an administrator sees another account's playback with client and title, a non-administrator gets 403, finishing ends it), in `src-tauri/src/remote.rs` against a real server (hidden for a non-administrator, shown after promotion) and in the real-app E2E run (hidden for an ordinary account).
- **Not done yet:** hardware encoders, a web client, per-library permissions, HTTPS. The independent security review and its fixes are described above.

## TD-15 Local artwork names

Kinora reads the file names that Kodi, Plex and Jellyfin already use, so an existing, curated library looks right on the first scan: `poster`/`folder`/`cover`/`movie` and `fanart`/`backdrop`/`background` in a movie's own folder, `<file>-poster` and `<file>-fanart` next to any movie, `<file>-thumb` for episodes, `poster`/`folder` in a season folder or `seasonNN-poster` (`season-specials-poster`) in the show folder, `poster`/`folder`/`show` and `fanart` in the show folder, `cover`/`folder`/`front` for albums (also above `CD1`/`Disc 2` folders) and `artist`/`folder` for artists. A folder that holds several movies is a category folder and its `folder.jpg` is ignored, and a library root is never treated as one item's folder. Images are copied into the cache rather than served from the media folder, so the webview's asset scope stays limited to the data folder.

## TD-16 NFO files

Kodi NFO files are the most common way people have already curated a library, so Kinora reads them during the scan, before local artwork and before online matching:

- **Which file:** `<file>.nfo` beside a movie or episode; `movie.nfo` in a folder that holds one movie; `tvshow.nfo` in a show folder (above `Season NN`); `album.nfo` and `artist.nfo` for music. Names match case-insensitively, a library root is never one item's folder, and a file over 4 MB is ignored.
- **Format:** XML parsed with `quick-xml` (entities and CDATA handled; the default `<rating>` inside `<ratings>` wins; the first entry of a multi-episode NFO), or the "URL only" form whose text is a TMDB, IMDb, TVDB, TVmaze or MusicBrainz link. Unknown elements are ignored.
- **Precedence:** an NFO is something the user wrote, so its fields are treated like a manual edit: they override earlier values, are added to `locked_fields`, and online providers fill in only what the NFO left out. The item stays `unmatched`, so matching still runs and adds artwork and missing fields.
- **Ids:** provider ids from the NFO are stored as external ids. The matcher uses a stored id first, and turns an IMDb or TVDB id into a TMDB or TVmaze id with the provider's lookup endpoint, so a correct NFO never depends on a title search.
- **Changes:** `nfo_signature` (`mtime-size`) records the file last applied. An unchanged NFO is skipped on later scans, so an edit made in the app afterwards stays until the NFO itself changes.
- Kinora does not write NFO files.
