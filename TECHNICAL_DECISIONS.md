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
| Linux X11 | Works | Supported for X11 window ids: Kinora creates a child window over the page's video area (`video_area.rs`) | GtkGLArea in a GtkOverlay under a transparent webview |
| Linux Wayland | Works | No foreign window IDs | libmpv software rendering in a GTK overlay |
| macOS | Works | Limited | NSOpenGLView/CAOpenGLLayer below the WKWebView |

**Choice.**

- **Default: (a) on every platform** (`video_surface = "window"`). It always works, and it is what the real-app tests exercise.
- **Experimental: (b) on Windows** (`video_surface = "embedded"`). It compiles (cross-checked for `x86_64-pc-windows-gnu`) but has not been run on Windows hardware, so the settings screen labels it experimental.
- **Experimental: (b) on Linux under X11.** `src-tauri/src/video_area.rs` creates a child X window of the main window (with `x11rb` on its own connection, so X errors are values rather than Xlib's process-wide handler) and gives its id to mpv as `wid`. The Now playing page shows a video box and reports its rectangle (CSS pixels; scaled by the window's scale factor, clipped to the scrolling content so the window never covers the sidebar) on resize, scroll and DOM changes; the child window follows it, and mpv's own window inside it is resized with it (mpv sizes it once, when it starts). A native window sits above the webview and would hide HTML, so it is unmapped while a menu, popover or dialog is open, on every other page and when nothing plays. Tested in the real app under Xvfb (`e2e/embedded.mjs`): the X display shows mpv's picture in the box and matches the webview with a menu open and on another page. macOS uses the player window.
- **Experimental Wayland embedding.** GTK reports the active display backend. On Wayland, a pass-through GTK overlay follows the same page rectangle. The display frame clock checks libmpv for updates while the area is visible. The software renderer paints video and subtitles into a reusable Cairo surface capped at 1920 × 1080. GTK scales it to the displayed size. The default mpv window remains available for full resolution and GPU presentation. The overlay holds a weak reference so switching players releases the old render context before its mpv handle.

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
- **FTS5** (`unicode61 remove_diacritics 2`) for search, kept in sync with triggers. Searching for "amelie" finds "Amélie"; the letters the tokenizer cannot fold are folded by a table of their own ([TD-27](#td-27-search-folds-the-letters-the-tokenizer-keeps)).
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
- **Years in titles.** The last `(year)` in the path is the film's year, because a release name puts the year after the title. A title that holds a year keeps it, so `2001 A Space Odyssey (1968)` is the 1968 film and `1917.2019.1080p.mkv` is the 2019 one. A title that is only a year (`1917`, `2012`) is a title: its year comes from the folder (`2012 (2009)/2012.mkv` is the 2009 film) or is left unknown (`2012.mkv`). A number at the end of a title stays in it (`Blade Runner 2049` and `Fahrenheit 451` lose it otherwise, read as season 20 episode 49 and season 4 episode 51), and a name whose only "title" is the extension (`2012.mkv`) or the folder (`folder/clip`) is read from its file name instead.
- **Show folders with a year.** `1923 (2022)/1923.S01E01E02.mkv` is the 2022 show `1923`: a trailing `(year)` is dropped from the top folder, and the year of an episode comes from its folders, never from the episode number.
- **The name is capped at 4 096 characters** (`PATH_MAX`, the longest a local path can be), so a path built in memory cannot make identification slow: hunch takes about a minute on a name of 2 MB in a debug build, and milliseconds on 4 KiB. Names that are not UTF-8 are read lossily.
- **Music.** Tags (artist, album artist, album, track, disc) come before the `Artist/Album/NN - Title` folder layout.

Tests in `kinora-media/src/identify.rs` cover the common layouts, plus the hard names above (a table of 17 films and 9 episodes), a 2 MB name that must identify in under 2 s and a path that is not UTF-8.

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
- Matching runs in the background after each scan, only for items that are not matched yet (and, once they failed, only on request). A candidate is applied automatically only above a similarity threshold that combines title similarity (whole-word prefixes count, and an apostrophe is dropped, so the release name `Schindlers.List` matches `Schindler's List`) and year distance; everything else is left for "Fix match".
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
- **WebDAV** uses the same pieces: `DavPool` lists folders with `PROPFIND` (Depth 1) and reads with ranged `GET` through `reqwest`, the proxy serves its files like SMB ones, and `NetworkFs` implements `RemoteFs` for both kinds, so libraries, mirrors and offline handling are shared. Addresses are kept unencoded (`https://nas/dav/Movies/Heat (1995)/Heat.mkv`) and encoded per request; addresses with credentials in them are refused. Only HTTP Basic authentication is supported (Digest is not), so `https://` is recommended; plain `http://` sends the password readable to anyone on the network. Redirects are not followed, so the password is never sent to another host. An `http(s)://` address outside every saved WebDAV location is handed to mpv unchanged, as before. A `PROPFIND` answer is untrusted: an answer over 8 MiB is refused, at most 10 001 responses are kept and only the direct children of the requested folder are listed ([TD-23](#td-23-webdav-listings)). Tested against WsgiDAV (`scripts/webdav-test-server.sh`, `crates/kinora-network/tests/webdav.rs`, run when `KINORA_TEST_DAV` is set) and in the real-app test; not yet against Nextcloud, Apache `mod_dav` or a NAS.
- **DLNA/UPnP** (`kinora-network::dlna`): the Network page searches for media servers with an SSDP `M-SEARCH` (multicast TTL 2, so it stays on the local network) the first time it opens in a run and when asked; servers found are kept in memory only. Folders are listed with ContentDirectory `Browse` (paged, at most 10 000 entries per folder) and files play by their HTTP URLs directly in mpv, with the server's title given to mpv (`LoadOptions.title`, mpv's `force-media-title`) so the player, history and Recent streams show it instead of `25.mkv`. Resume and history use the file URL, so they are lost if the server renumbers its files (minidlna keeps numbers while its database is kept). Everything a device on the network sends is treated as untrusted: answers are size-limited and time-limited, their XML is parsed within fixed caps ([TD-24](#td-24-dlna-answers)), a discovery answer is used only if its description URL is on the address that answered, the control URL must be on the description's host, and file URLs must be on that host or on a private (local network) address; redirects are not followed and the system proxy is bypassed for these requests. DLNA folders are not offered as library folders: they are the server's own views (by folder, by genre, by date) without file names, NFO files or artwork beside the media, so the scanner's rules do not apply; for a library, use the same NAS over SMB or WebDAV. Tested against minidlna 1.3 (`scripts/dlna-test-server.sh`, `crates/kinora-network/tests/dlna.rs`, run when `KINORA_TEST_DLNA` is set) and in the real-app test; not yet against Gerbera, Plex, Jellyfin or a NAS's own server.

## TD-13 Plugins (phase 7, first part built)

- **Format.** A plugin is a folder holding a manifest (`kinora-plugin.toml`) and a WebAssembly **component** that targets a world in `crates/kinora-plugins/wit/plugin.wit` (WIT, package `kinora:plugin@0.1.0`). Components run in **wasmtime** (`kinora-plugins` crate). The first world is `metadata-provider`: the plugin exports `metadata.search(query) -> result<list<candidate>, string>` and imports only Kinora's `host` interface (`log`, `http-get`). Developer guide: [docs/PLUGINS.md](docs/PLUGINS.md); example: `plugins/tvmaze-example`.
- **No ambient access.** The host links no WASI at all, so a plugin has no filesystem, clock, environment, randomness or sockets; a component that imports WASI (built for `wasm32-wasip2` with `std::fs`, say) fails to load, before it is installed. The only way out is `http-get`, which reaches a URL only when its host (or `host:port` for a port other than 80/443) is one the user granted; URLs with credentials, other schemes and redirects are refused (a redirect comes back to the plugin as a 3xx response, not followed), bodies are capped at 4 MiB, at most 20 requests per call (refused ones count too), 15 s per request. Host names must resolve to public addresses: a granted name that points at loopback, a private or link-local range, CGNAT, ULA or an IPv4 address wrapped in IPv6 is refused, so a DNS record cannot turn a grant into access to the local network. A host granted as an IP address (or `localhost`) is the user's explicit choice and is not filtered. Plugin requests use no proxy, since a proxy would resolve names itself; a plugin therefore does not work where only a proxy reaches the internet. An image URL a plugin returns is dropped unless it too is on a granted host, and the poster of a match is downloaded with the plugin's own client under the same rules (no redirects, public addresses, at most 20 MiB, must be an image), not by the metadata client, so a plugin cannot make Kinora fetch from other hosts on its behalf. Text it returns is cut to sensible sizes and stripped of control characters; at most 50 candidates.
- **Permissions** are declared in the manifest (`[permissions] network = ["api.example.org"]`, exact host names, no wildcards) and shown in the install dialog, where nothing is ticked until the user ticks it. The granted list is stored in `plugins.granted_permissions` as strings (`network:api.example.org`); granting something the manifest does not ask for is refused. Reading the manifest runs no code; it and the component must be regular files (not links, devices or pipes) of at most 64 KiB and 32 MiB, and all file work runs off the async threads. Installing copies only the manifest and the component into a staging folder, reads the manifest again from the copy and requires the id the dialog showed (so a folder changed after the user looked at it is not installed under their grant), compiles the copy and instantiates it once, records it, and only then replaces `plugins/<id>/`; a broken or incompatible plugin is never installed. Updating replaces the grants with the new choice. Removing accepts only a well-formed id of an installed plugin.
- **Limits and isolation.** Every call gets a fresh instance (no state survives between calls) on a blocking thread, with a fuel budget (about 2·10⁹ instructions), one linear memory of at most 64 MiB (a second memory is refused, so the cap is the whole budget), at most 100 000 table elements, and 30 s of wall-clock time enforced by epoch interruption (a thread advances the engine's epoch every 100 ms). Host calls do not use fuel, so they are limited themselves: at most 1 MiB passed to the host per call (plus twice the body limit, since copying a response body into the plugin counts too: with 1 MiB alone, any response over about 1 MiB ended the call, although bodies of up to 4 MiB were allowed), 500 log lines and 256 KiB of log text, and the request limits above; going past one ends the call. A plugin that loops runs out of fuel or time, one that allocates without end hits the cap, one that logs or asks for refused URLs in a loop is stopped, and a panic is a trap: each ends that call with an error, and the next call works. A request in flight ends at its own 15 s timeout, so a call ends at most that long after its 30 s. "Fix match" also gives each plugin 30 s and leaves out one that fails.
- **Extension point built: metadata, in "Fix match" and automatic matching.** Running metadata plugins are asked alongside the built-in provider; their candidates are listed after its own, labelled "Plugin" with the plugin's name (also when there is no built-in provider for the kind, such as films without a TMDB key). Applying one sets title, year, overview, genres and poster (from a granted host) like a provider match, records `plugin:<id>` as the external id and marks the match manual, so automatic runs keep it. Any match the user picks (from a plugin or a provider) first drops the ids and provider collections of the item's previous match, so "Refresh metadata" follows the new choice instead of going back to the old one; refreshing a plugin match asks that plugin again by the item's title and keeps the match as it is when the plugin is off or no longer offers the same id; an NFO beside the file still wins, as it does over every provider. Automatic matching (after a scan, and "Refresh metadata") asks running plugins too, through `kinora_metadata::ExtraProviders`, which `PluginService` implements: when the built-in provider finds no acceptable candidate, or there is none (films without a TMDB key), plugin candidates are scored like a provider's (same title/year score and threshold) and the best is applied, its poster fetched with the plugin's own permissions. With no built-in provider and no plugin match the item stays pending, as before, so adding a key later still matches it. Albums are left to "Fix match", since plugins do not report the artist that album matching checks.
- **Extension point built: subtitles.** A `subtitle-provider` plugin exports `subtitles.search(query)` and `subtitles.download(id)`. The query is what plays: a film's title and year, or a show's title with season and episode, the preferred subtitle languages from Settings and the library file's name (not its folder, and not the URL of the local stream proxy). "Find subtitles…" in the player's subtitle menu asks every running subtitle plugin, lists what they found (language, name, plugin, format) and lets the title be edited. Results in a format other than SRT, WebVTT or ASS/SSA are dropped, language codes keep only letters and dashes, at most 100 results. The plugin downloads the file itself through `http-get`, so only granted hosts are reached. Kinora then checks it: at most 4 MiB, no NUL bytes, and it must look like its format (`-->` in SRT, `WEBVTT` or `[Script Info]` at the start). It is read as UTF-8, or else as Windows-1252, which older subtitle files often are. A byte-order mark is removed. Only a subtitle a plugin offered in a recent search can be loaded. The file is written to `cache/subtitles/<plugin>-<hash>.<language>.<format>` (no name from the plugin reaches the path) and loaded into mpv for the current playback. It is also remembered in `downloaded_subtitles` under the same location key as resume points, and loaded again (when the file is still there) whenever that location plays; tested in the real app by playing the film again. Downloaded subtitles are not per user: they are files on this computer, and every profile sees them.
- **Extension point built: item actions.** An `item-actions` plugin exports `actions.actions(item)` and `actions.run(id, item)`. The item is what the page shows: kind, title, year, the show's or artist's title, season and episode, and the item's ids at metadata sources. The item page asks every running action plugin when it opens (15 s each; one that fails or is slow is logged and left out) and lists at most 10 actions per plugin under "Plugin actions", without the ones lacking an id or a label. `run` returns a message (cut to 2000 characters, control characters removed) or a link. Kinora never opens a link by itself: the dialog shows the whole address and the browser opens only on "Open link". A link must be http(s), at most 2000 characters, with no user name or password (`https://bank.example@evil.example/` reads like another site), checked by `check_link`. Only an action the plugin offered for that item can be run, and only a link an action returned can be opened, once (`open_plugin_link` refuses any other address, so the command cannot be used to open arbitrary pages). Links open with the `open` crate and the system's handler, never through a shell: an argument to `xdg-open` (or `open` on macOS), and on Windows an environment variable read by PowerShell's `Start-Process`, or an argument to `explorer.exe`; its `insecure` feature, which would use `cmd /c start`, is off. The address is the `url` crate's normalised form, so it has no spaces or quotes and always starts with `http`. Tested by host tests (actions tidied and capped, the item reaching the plugin, bad and disguised links refused, kinds kept apart, `check_link` on file, javascript, custom-scheme and user-name addresses) and in the real app, where a stand-in `xdg-open` records what would open: the menu, a message, a link asked about first, nothing opened on Cancel, opened once on "Open link", a second open and an arbitrary address refused, and the menu gone once the plugin is removed.
- **Not done yet:** per-plugin settings, plugin updates from a catalogue, signing. The Fix-match dialog gives a plugin's poster URL (on a granted host) to the interface, as it does providers' images, so the webview's own fetch is not held to the public-address rule. The interface's content security policy allows images only from TMDB, TVmaze, the Cover Art Archive and archive.org, and a tile whose image fails to load shows none, so a plugin poster on any other host does not appear. `e2e/csp.mjs` checks the policy in a build with the frontend embedded (Vite's dev server, which the main E2E run uses, sends none): an image served from another host is refused while a `data:` image loads, a fetch to that host is refused, and so is `eval` of a string. When the match is applied, the poster is fetched by the plugin host under the plugin's rules.
- **Tested** by `crates/kinora-plugins/tests/host.rs`, which builds a test plugin (`tests/guest`) for wasm32 and wraps it as a component: a search answered, results cut to size and images off granted hosts dropped, an endless loop out of fuel, endless allocation stopped by the memory cap, a panic, the plugin working again afterwards, no filesystem (and the WASI build refused at load), the network reaching only granted hosts (asked for but not granted, another port, credentials, `file:`, `ftp:`), redirects not followed, the body cap, a grant not asked for, broken manifests and components, symlinked manifests and components refused, a plugin that logs without end or asks for a refused URL without end stopped (the server never hit), an endless loop with unlimited fuel stopped after its wall-clock time, and posters fetched only from granted hosts (not an image, a redirect, a host not granted, `file:` and an image over the cap all refused). A second test component (`tests/subtitle-guest`) checks subtitle plugins: results tidied (an unknown format dropped, control characters and markup gone from a language), SRT with a byte-order mark, Windows-1252 converted, WebVTT, a page that is not a subtitle, a file over the cap, a download that never ends, a file on a host not granted, an SRT offered as WebVTT, and plugins held to their kind (a subtitle component declared as a metadata plugin does not load, and neither kind is asked for the other's work). A metadata plugin now receives a 2 MiB response, which the old host-call budget stopped. Unit tests cover the public-address filter (loopback, private, link-local, CGNAT, ULA, mapped and NAT64 addresses) and the file checks. The example plugin is built and checked to need its grant; an opt-in test (`--ignored`) finds a show on the real TVmaze with it. Manifest parsing has unit tests; `kinora-db` tests the stored grants. The real-app E2E run reads the manifest, refuses a grant not asked for and an install under another id, refuses removing a path-like id, installs the plugin with nothing granted (only the two files copied), shows it with its permission "not allowed", gets its candidate in "Fix match" and applies it (title, genre, external id, manual match), turns it off (no longer asked) and removes it (folder deleted). For subtitles it installs the subtitle test plugin with a grant for a local file server, plays a film, opens "Find subtitles…" from the player's subtitle menu, checks the query (the film's title and year and its file's name), lists the six results, loads one with its button and checks that the player has a selected external subtitle track and that the file is in the subtitle cache. It also checks that a page offered as a subtitle and an id no search offered are refused. The install dialog was checked in the browser build: nothing ticked at first, only the ticked host granted.

## TD-14 Media server (phase 6, first part built)

- **Stack.** An `axum` HTTP API in the `kinora-server` binary (`crates/kinora-server`). It opens the same `library.db` as the desktop app (SQLite in WAL mode allows both at once), so a library scanned by the app is served without a second copy. It has no UI of its own yet; it runs headless and is managed from the command line (`add-user`, `set-password`, `delete-user`, `list-users`).
- **Network exposure.** It listens on `127.0.0.1:8686` by default. Any other address is refused unless `--allow-lan` is given **and** an administrator with a password exists (`check_bind`, unit-tested; the binary was also run to check both refusals). It does not speak HTTPS, so it is meant for a home network only and the port must not be forwarded to the internet; the startup log says so when it listens beyond the computer. There is no relay, no discovery broadcast and no telemetry.
- **Accounts.** Passwords are hashed with Argon2id (19 MiB, 2 passes, 1 lane, the OWASP minimum) as PHC strings, so parameters can be raised later. New passwords need at least 8 characters. The desktop app's local user (id 1) has no password and cannot sign in. Changing a password ends all of that account's sessions. Only administrators list, create and delete accounts, an administrator cannot delete their own account, and the last administrator who can sign in cannot be deleted at all (through the API or `delete-user`; checked in the same SQL statement as the deletion, so two deletions at once cannot both pass).
- **Sessions.** Signing in returns a random 256-bit token; the `sessions` table keeps only its SHA-256 hash, so a copy of the database does not let anyone sign in. Tokens last 30 days, end sooner when unused for 14 days (`SESSION_IDLE_SECS`), and are accepted only in the `Authorization: Bearer` header, never in URLs (no tokens in logs or history). Signing out deletes the session.
- **Sign-in throttling.** Five failures within 15 minutes for one user name, or ten from one address (IPv6: one /64, which a single machine can rotate through), block further attempts for that name or from that address until the window ends (HTTP 429 with `Retry-After`). An attempt is counted as soon as it starts, before Argon2 runs, so a burst of parallel guesses gets no further than guesses one at a time. A success clears the name's failures but not the address's, so an account holder cannot wipe out guesses spread over other names by signing in themselves. Names longer than 64 characters are refused without work, and each throttle table holds at most 10 000 keys (beyond that, new names get 503 rather than evicting entries). Changing one's password is throttled the same way, by account name, so a stolen token cannot be used to guess the password. Someone on the network can still lock an account out for 15 minutes by guessing wrong; a per-address-only rule would let an attacker with many addresses guess freely, so the name rule stays. Unknown names cost the same Argon2 work as wrong passwords and get the same answer.
- **Argon2 concurrency.** Each check takes 19 MiB and a core. At most as many run at once as the machine has cores (1 to 8); a request waits up to 5 seconds for a turn and otherwise gets 503, so parallel sign-ins cannot exhaust the memory of a small home server.
- **Per-user state.** `Database::for_user` gives a handle that reads and writes watched flags, resume points, history, favourites, playlists and chosen versions for one account; the server builds one per request from the session. Every library is visible to every account (there are no per-library permissions yet).
- **Paths.** Non-administrators never see paths on the server's disk: library folders are left out and file and subtitle paths are reduced to file names.
- **Direct play.** `GET /api/items/{id}/stream` serves the item's file (the account's chosen version, else the best one) with HTTP ranges. Images are served only from the data folder's `cache/`; a path in the database that resolves elsewhere gives 404. A file on a saved SMB or WebDAV location is read through the same token-protected stream proxy the desktop app uses (`kinora-network::Shares`, started on first use): the request's range goes to the proxy and its status, length, range and type come back, and ffmpeg reads the proxy URL when such a file is transcoded. The share's password comes from the keychain of the user running the server, the same entry the desktop app saved, so the server must run as that user (on a headless machine without a keychain service, files on shares answer 502 with the reason). A refused login, an unreachable share or a file no saved location covers is a 502 with a message. Tested against the Samba and WsgiDAV test servers (`crates/kinora-server/tests/shares.rs`: the whole file, a range, HLS at 144p, no token, a wrong saved password).
- **M3U/M3U8 import.** A playlist file is untrusted. `kinora_core::m3u::parse` reads at most 8 MiB, keeps at most 10 000 entries, skips lines over 4 096 bytes (a cut path would name another file), refuses locations holding NUL or control characters, and shortens titles to 512 characters; durations that are negative, not finite or over a year are unknown. Relative paths (either separator) are resolved inside the playlist's folder and a path that climbs out with `..` is refused; absolute paths are kept, as playlists commonly name files elsewhere. `file://` URLs must be `file:///path` or `file://localhost/path`. Only `http`, `https`, `rtsp`, `rtmp`, `rtmps`, `mms` and `mmsh` URLs are accepted, because mpv gives other schemes (`edl://`, `lavf://`, `fd://`) meanings beyond a network address. `import_playlist` reports `skipped` and `truncated`, and the page shows a message. Tested by unit tests in `m3u.rs` (not through the desktop UI).
- **HLS transcoding.** `POST /api/items/{id}/transcode` (`maxHeight`, `maxVideoKbps`, `start`) starts ffmpeg writing an HLS event playlist with 4-second MPEG-TS segments into `cache/transcode/<random session id>/` and answers once the first segment exists. Video is copied when it is 8-bit H.264 within the height and with no bitrate cap, otherwise encoded with libx264 (`veryfast`, CRF 23, a keyframe at every segment boundary) and scaled down (never above the source); audio is copied when it is AAC or MP3, otherwise encoded to stereo AAC. Playlist and segments are served only to the account that started the session, and only names of the form `index.m3u8`/`segNNNNN.ts`. A session ends when its owner deletes it, after 5 minutes without a request, or with the server (ffmpeg is killed with it); the folder is deleted. At most `--max-transcodes` sessions (default 3) run at once, and one account may hold at most 2 of them and never all of them unless there is only one slot (with 2 in total, one each), so another account can always start one; more get 503. The segments keep the file's own timestamps (`-copyts`, mux delay 0), so a session started at `start` says where in the film it is. Seeking beyond what has been encoded needs a new session with `start` (the desktop app starts one; see "Streaming at a lower quality"). Hardware encoders and subtitles in the stream are not done yet. Tested with generated media (`crates/kinora-server/tests/transcode.rs`): a 720p clip encoded to 360p from 2 s in (the first segment's video starts at 2 s) and copied at 720p (checked with ffprobe on a fetched segment), FFmpeg's HLS client following the playlist with the Authorization header, ownership, file names, stop, limits and idle reaping.
- **Hardening.** Request bodies are limited to 64 KiB; responses carry `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer` and `Cache-Control: no-store`; no CORS headers are sent, so other web pages cannot call the API from a browser. The server runs its own accept loop on hyper (`serve_with`, `Limits`): a client has 15 seconds to send a request's headers (also while a kept-alive connection waits), a response must start within 60 seconds (a streamed body may then take as long as it needs), and at most 512 connections are open, 32 per address (IPv6: per /64); beyond that new connections are closed at once. Requests must name the server by an IP address, `localhost`, a name without dots or a name under `.local`, `.home.arpa`, `.lan` or `.internal`; other names need `--allow-host NAME`, which defeats DNS rebinding (a web page pointing a name it controls at the server). Transcode requests are range-checked (`maxHeight` 144 to 4320, `maxVideoKbps` 100 to 200 000) and never scale above the source.
- **Security review.** An independent review (a separate agent with no part in writing the code, December 2026) probed a running server and found two high, two medium and four low issues: parallel sign-ins could exhaust memory, the throttle could be raced (272 guesses got through one burst), the desktop app's token could leak through mpv to other hosts, and idle connections could make the server unreachable; plus a weak per-address throttle, an unthrottled password change, DNS rebinding and unchecked transcode parameters. All eight are fixed above and covered by tests; the review's own probes were run again afterwards (a burst now gets 5 answers of 401, then 429, with a peak of about 100 MB instead of 3 GB; a password-change burst 5 × 400 then 429; slow requests are closed). Since then: sign-ins unused for 14 days end; ffmpeg on the server reads a file on a share through a ticket URL that opens only that file and only while the session runs (`StreamProxy::ticket`), not the proxy's master URL, which other users of the computer could have read in the process list; and ffmpeg may open only the protocol its input needs (`file`, or `http,tcp` for the proxy) and no demuxer that opens other inputs named inside a file (HLS, DASH, concat, image sequences, filter graphs, RTP/RTSP/SDP), so a playlist posing as a film cannot make the server fetch other hosts (tested with a playlist naming a listener that is never contacted, and against WsgiDAV for tickets). One account can no longer hold every transcode slot (see HLS transcoding). Deleting the last administrator, once possible from the command line while the server ran, is refused. 502 answers no longer name the network location or its address (the reason goes to the server's log).

- **Tested** by `crates/kinora-server/tests/api.rs` over real HTTP (sign-in, identical answers for unknown names and wrong passwords, throttling, a burst of 30 parallel guesses, the password-change throttle, the header timeout, connection limits and the Host check, tokens stored hashed and refused in URLs, sign-out, per-user progress and watched state, the local user left alone, admin-only account management, password change ending sessions, paths hidden, ranges, images confined to the cache, oversized bodies) and `crates/kinora-db/tests/users.rs`.
- **The desktop app as a client.** Saved servers live in `remote_servers` (migration 0007): name, `http(s)://host[:port]`, user name and the name of a keychain entry. Signing in first checks `/api/health` (so a password is never sent to something that is not a Kinora server), then stores the token in the keychain; the password is not kept. The client (`kinora-network::kinora`) does not follow redirects, caps answer sizes ([TD-32](#td-32-answers-from-a-kinora-server)) and shows a server's error as one short line. Browsing passes the server's item queries through; posters and backdrops are downloaded to `cache/remote/<server>/` (a name includes a hash of the server's image path, so a changed poster gets a new file; refetched after a week) and shown like local artwork. Playback records and resumes `{server}/api/items/{id}/stream`, but mpv opens a URL of a local proxy (`kinora-network::ServerProxy`) instead, which adds the token itself. mpv never holds the token: FFmpeg sends a header it was given to every host a redirect, an HLS playlist or a playlist file names, so a file in a server library that is really a playlist would send the token elsewhere. The proxy listens on `127.0.0.1` only, its URLs carry a random secret, it passes on only the item stream and HLS session files of a saved server, follows no redirects (they become 502) and passes back only status, type, length and range. Before playing, the server's resume points for the queued items are copied to the local database; while playing, progress is posted to the server every few seconds and when playback ends (finished marks it watched there). A refused token asks the user to sign in again; removing a server signs out on it, deletes the keychain entry and the cached images. Over plain `http://` the token crosses the network unencrypted, which the add dialog says. Tested in `src-tauri/src/remote.rs` against a real server started in the test, in `crates/kinora-network/tests/kinora_server.rs`, in `crates/kinora-network/tests/server_proxy.rs` (a redirect and a playlist naming another host: that host is never contacted and the token never reaches the player), and in the real-app E2E run.
- **Downloads (offline copies).** The Downloads page lists copies of server items kept in `downloads/<server>/<item>-<title>.<ext>` below the data folder (table `downloads`, migration 0008; the poster is copied beside it). A download fetches the item's direct-play stream into a `.part` file, records progress every half second, and on completion checks the byte count against the server's size and renames the file. Pausing aborts the transfer; resuming asks for `Range: bytes=<have>-` and appends when the server answers 206 (from the start otherwise). A 206 answer is kept only when its `Content-Range` starts at the byte asked for; a body longer or shorter than that range, or a body that does not reach the size the server announced, fails the download instead of finishing it, and the `.part` file keeps the bytes that did arrive so the next try resumes from them. Downloads cut off by quitting the app are marked paused at the next start. A finished copy plays as a local file; before it plays, the server's resume point is copied in if the server answers within 3 seconds, and progress for the copy is posted to the server like progress for a stream (failures only logged). Removing a server deletes its downloads. **Smaller copies** (1080p, 720p or 480p) ask the server for an HLS session at that height; the app fetches the playlist and its segments itself, with the token in the header (so the token never appears on a command line, where other users of the computer could read it), and pipes the MPEG-TS segments into a local ffmpeg that remuxes them into MP4 (`-c copy`, `+faststart`). Segment names are checked before they are requested; progress is the encoded duration against the item's running time; the server session is ended when the copy finishes or fails; a paused smaller copy starts over when resumed. Tested against a real server in `src-tauri/src/downloads.rs` (a generated 720p clip downloaded as a 240p MP4 with audio and its full length, the server session ended) (whole file, resume proven by a marked prefix that survives, pause, offline progress and resume point, removal) and against a canned loopback server there (a body cut off before its `Content-Length`, a chunked body cut off without its last chunk, a body larger and one shorter than its `Content-Range`, and a range that starts at another byte: each is failed, never done, and its `.part` keeps what arrived; the truncated answer resumes from the part and finishes) and in the real-app E2E run (download through the panel's menu, the Downloads page, play the copy, remove it, then a 480p copy checked with ffprobe).
- **Streaming at a lower quality.** Each saved server has a streaming quality (original, 1080p, 720p or 480p; `remote_servers.stream_max_height`, migration 0010, chosen on the server's page). With a height set, playing an item asks the server for an HLS session at that height starting at the local resume point, and mpv opens the session's playlist through the local proxy. The server keeps the file's own timestamps (`-copyts`, with the MPEG-TS mux delay at 0), and the player is told not to rebase them (`rebase-start-time=no`, `LoadOptions::absolute_time`), so the position is film time: resume points and progress sent to the server stay right although the stream began part-way through. A stream copied rather than encoded starts at the keyframe before the resume point, so a few seconds early. The length shown is the item's running time from the server (`LoadOptions::duration`), not the part encoded so far. The app ends the previous session on the server when the next item starts (each account may run two). A seek before the point the session started at, or past what it has encoded so far (less 4 s, as the last segment may still be being written; mpv's own `duration` is the encoded length), starts a new session at the target instead (`PlaybackService::seek`): the same file is reopened there with the current track choices, delays and pause state, and the reload counts as the same play, so it adds no history entry and saves no end; an end the old stream reports while the new one is being started (it may reach the end of what was encoded meanwhile) is ignored too, so the queue does not move on. Seeks made with mpv's own keys in a separate player window bypass this and stay within the encoded part. Tested by `crates/kinora-playback/tests/mpv_playback.rs` (a stream started 3 s in reports film time, the known length and its own 3 s; the next file counts from 0 again), `src-tauri/src/downloads.rs` (against a real server: the session is started at the resume point, its playlist served through the proxy, the previous session ended, back to the original file) and in the real-app E2E run (480p chosen in the UI, the film streams at 480 lines from 5.7 s, its resume point being 5.5 s, with its 8 s length; a seek to 1 s restarts it there, still at 480 lines, with no new history entry).
- **Playing now.** The server keeps, per sign-in session, the item a device last reported progress for, its position and length; an entry ends when the item is reported finished or after 90 seconds without a report (players report every few seconds while playing). `GET /api/playing` lists them for administrators only, with the account, the device's client name, the item's title and whether the server is transcoding it for that account; the app shows the list as "Playing now" on the server's page, refreshed every 10 seconds, when the signed-in account is an administrator there (others get 403 and see nothing). Kept in memory, so a restart clears it. Tested in `crates/kinora-server/tests/api.rs` (an administrator sees another account's playback with client and title, a non-administrator gets 403, finishing ends it), in `src-tauri/src/remote.rs` against a real server (hidden for a non-administrator, shown after promotion) and in the real-app E2E run (hidden for an ordinary account).
- **API reference.** [docs/SERVER_API.md](docs/SERVER_API.md) lists every route `router()` registers: its method, path, sign-in requirement, request and response fields and error codes, plus the shared error table, the `Host` rules and the data types. `crates/kinora-server/tests/api_docs.rs` reads the router's source and the document's marked route table and fails when a route has no row (or a row has no route), so a new endpoint cannot be added without documentation. The route coverage is tested; the field descriptions are written from the handlers, not checked against them.
- **Not done yet:** a web client, per-library permissions, HTTPS. The independent security review and its fixes are described above.

## TD-15 Local artwork names

Kinora reads the file names that Kodi, Plex and Jellyfin already use, so an existing, curated library looks right on the first scan: `poster`/`folder`/`cover`/`movie` and `fanart`/`backdrop`/`background` in a movie's own folder, `<file>-poster` and `<file>-fanart` next to any movie, `<file>-thumb` for episodes, `poster`/`folder` in a season folder or `seasonNN-poster` (`season-specials-poster`) in the show folder, `poster`/`folder`/`show` and `fanart` in the show folder, `cover`/`folder`/`front` for albums (also above `CD1`/`Disc 2` folders) and `artist`/`folder` for artists. A folder that holds several movies is a category folder and its `folder.jpg` is ignored, and a library root is never treated as one item's folder. Images are copied into the cache rather than served from the media folder, so the webview's asset scope stays limited to the data folder.

## TD-16 NFO files

Kodi NFO files are the most common way people have already curated a library, so Kinora reads them during the scan, before local artwork and before online matching:

- **Which file:** `<file>.nfo` beside a movie or episode; `movie.nfo` in a folder that holds one movie; `tvshow.nfo` in a show folder (above `Season NN`); `album.nfo` and `artist.nfo` for music. Names match case-insensitively, a library root is never one item's folder, and a file of 4 MB or more is ignored.
- **Format:** XML parsed with `quick-xml` (entities and CDATA handled; the default `<rating>` inside `<ratings>` wins; the first entry of a multi-episode NFO), or the "URL only" form whose text is a TMDB, IMDb, TVDB, TVmaze or MusicBrainz link. Unknown elements are ignored.
- **Limits:** an NFO is untrusted input, so the reader (`kinora-media::nfo`) only looks at the first 4 MB (the library reads no more than that of a file), stops at 20 000 elements, at 32 levels of nesting and after 64 KiB of text for one element, and keeps at most 32 ids, 100 genres and 1 000 names per list of credits; a text longer than 4 MB before the first `<` is only searched for ids in its first 4 MB. Parsing is therefore linear in the input and uses bounded memory, and it never panics: invalid UTF-8 is read lossily by the library, unknown or out-of-range entity references are dropped, and broken or truncated XML keeps what was read (`crates/kinora-media/src/nfo.rs`, tests with 50 MB, a million nesting levels, thousands of repeated tags, entity references, invalid UTF-8 and truncated XML; larger files are ignored by `kinora-library`).
- **Precedence:** an NFO is something the user wrote, so its fields are treated like a manual edit: they override earlier values, are added to `locked_fields`, and online providers fill in only what the NFO left out. The item stays `unmatched`, so matching still runs and adds artwork and missing fields.
- **Ids:** provider ids from the NFO are stored as external ids. The matcher uses a stored id first, and turns an IMDb or TVDB id into a TMDB or TVmaze id with the provider's lookup endpoint, so a correct NFO never depends on a title search.
- **Changes:** `nfo_signature` (`mtime-size`) records the file last applied. An unchanged NFO is skipped on later scans, so an edit made in the app afterwards stays until the NFO itself changes.
- Kinora does not write NFO files.

## TD-17 Interface translations

- **Approach.** A small module of our own (`src/i18n`), not a library: the English text is the key (`t("Play")`), with `{name}` placeholders (`t("{n} of {total}", { n, total })`), `tn(n, one, other)` for counts and `msg()` to mark strings in module-level constants that are translated where they are shown. A missing translation falls back to English. Swedish lives in one file per source file (`src/i18n/sv/pages_ItemDetail.ts`), merged with `import.meta.glob`, so translations sit next to nothing else and can be edited without touching code.
- **Why not i18next or FormatJS.** The interface needs two languages, plain placeholders and one/other plurals (English and Swedish pluralise the same way); a library would add runtime size and an extraction tool without changing what the code looks like. ICU plural rules can be added if a language with more forms arrives.
- **Choosing the language.** Settings → Interface → Language (`interface.language`, `en` or `sv`, default English). The whole interface is drawn again when it changes (the router is keyed by the language) and `<html lang>` follows it, so screen readers pronounce it right. Dates and numbers use `sv-SE` or `en-GB`.
- **Durations and "time ago".** `src/lib/format.ts` writes a duration as `m:ss` below an hour and `h:mm:ss` above it, counting hours past a day (`25:01:01`); missing, negative or non-finite seconds are `0:00`, in both languages. `relativeTime` says "just now" for the first minute, then the largest whole unit that fits (minutes, hours, days, weeks, 30-day months and 365-day years, singular for one and plural otherwise) through `tn`, so the text is Swedish in Swedish. A timestamp ahead of the clock (clock skew, or a network server whose clock is wrong) is "just now" too, as is a value that is not a number (a corrupt row, never "Infinity years ago"). `src/lib/format.test.ts` checks every boundary, negative, NaN and infinite input, a far-future date and every unit in both languages; the cases for a value that is not a date fail without the non-finite check.
- **What is not translated.** Text from the backend (error messages from Rust, the server or plugins), and data: titles, overviews, names, file names. Rust error messages stay English for now.
- **Kept complete by a test.** `src/i18n/i18n.test.ts` scans every source file for strings passed to `t`, `tn` and `msg` and fails when one has no Swedish translation or its placeholders differ; the real-app E2E run switches to Swedish in Settings, checks the sidebar and a library page, and switches back.

## TD-18 Accessibility checks

- **Automated.** The real-app E2E run loads axe-core (WCAG 2 A/AA rules) into the window and checks eleven pages with real content (home, movies, TV, a film's and a show's page, search, collections, playlists, network, plugins, library settings) in the dark and the light theme; any violation fails the run. The browser build was checked the same way on every route.
- **What it found and what changed.** The faint text colour was 3.0:1 against the background in the dark theme and 2.6:1 in the light one; it is now `#848a9c` / `#676b7a` (at least 4.5:1 on the background and the two main surfaces, still lighter than the muted colour). The light theme had kept the dark theme's danger and success colours (under 3:1 on white); it has its own now (`#b0202f`, `#0f7a57`). Empty states used `h3` under an `h1`; they use `h2`, and an empty state that stands in for a whole page ("Item not available", nothing playing) is that page's `h1`.
- **Accent text in the light theme.** Accent-coloured text (badges such as "Plays by default", labels, icons) used the accent itself, #e8622a, which is 2.6 to 3.4:1 on the light theme's surfaces. axe found it only once the checked film page was the one with two versions, so the run now always checks that page. In the light theme such text now uses #a63f14 (`--k-accent-text`): 4.7:1 or more on the page, cards and the accent tint, and about 4.3:1 on the darkest surface. Buttons and the gradient are unchanged. A run without the change fails on that badge; a run with it passes.
- **Keyboard.** The same run presses Tab forty times on the movies page, a film's page and the playback settings and fails when focus stops on something without a visible indicator (the accent outline, or the accent border of fields) or without a name; it reaches the sidebar, the library filters, each poster and its play button, every action on the item page and every setting. The browser build was probed the same way on all eighteen routes. Dialogs are native `<dialog>` elements opened with `showModal`, so the browser traps focus inside them and closes them on Escape.
- **Orca.** `e2e/screen-reader/check.sh` runs the app under xvfb with the accessibility bus and Orca 46 (speech to speech-dispatcher's silent module; Orca's debug file records each utterance), presses keys with xdotool and checks what Orca said. Tabbing through the home page and the sidebar, Orca reads every button and link by name ("Open URL push button", "Plugins link"), the search box ("Search all libraries entry"), and the landmarks it enters ("landmark Main" for the sidebar, the page's name for the content). Before this, moving to another page said nothing: focus stayed on the pressed control, or fell to the window when the page took that control with it, and the next Tab started again at the top of the window.
- **Moving to another page** (`useRouteFocus`). The document's title (`Movies – Kinora`) and the content landmark's name follow the page's `h1` (the home page names itself "Home", not its greeting). When the control that led to the page is gone, focus goes to the content area, so Orca says the page's name ("landmark Settings") and Tab continues inside the page; when it is still there (a sidebar link, the search box being typed in) it stays. The settings sections count as one page. Three WebKitGTK and Orca details shape this: Orca's WebKitGTK script ignores focus on a heading (a focused `h1` says nothing), it has no live-region support (a polite status region announcing the page is still there for other screen readers, untried), and WebKitGTK does not tell screen readers when an element's name changes, so the content area is made anew for each page.
- **One `h1` per page, kept by a test.** `src/pages/headings.test.tsx` renders each page the router mounts (`App.tsx`) against the in-memory mock in the states it opens in — home, search with and without a query and with no match, the player idle and playing, each library section with a library and with none, an item and a person found and not found, the collection and playlist list and detail, the network list, a sourced folder, a folder that cannot be opened, a DLNA folder, a Kinora server added and not there, downloads, plugins and every settings tab — waits for the answers, asserts exactly one `h1` named as expected, then lets a short settle pass and checks again, so a heading drawn with the answers cannot hide a second one. No page needed a fix. The test fails when the `h1` is removed from `PageHeader` (11 of its 14 cases), when a second `h1` is added to Downloads, and when `page` is dropped from the player's empty state (each checked here and restored). A page that shows nothing while its data loads (an item, a person, a collection's or a playlist's detail) is checked once the answers arrive, which is what `useRouteFocus` waits for.
- **Known gaps.** axe cannot judge text on gradients: the primary buttons' white text on the orange gradient is about 2.4–4.2:1, below AA for normal-size text, and needs a design decision (darker text or a darker accent). Orca has been run only under xvfb, by the script above, not by a person on a desktop; NVDA (Windows) and VoiceOver (macOS) have not been tried. Reduced motion (the setting and `prefers-reduced-motion`) turns transitions and animations off.

## TD-19 Large libraries

- **Paged grids.** Library grids ask for 200 items at a time (`list_items` with `limit`/`offset`) and the next 200 when the end of the grid comes within 800 px of the view, or with "Load more"; the header shows the real count from `count_items`, which uses the same filters. "All libraries" is one query with `library_ids`, so the database sorts across libraries instead of the interface merging lists. Every sort ends with the item id, so pages never repeat or skip an item when titles, years or ratings tie. Before this, each library's grid loaded at most 2000 items and silently left the rest out. A Kinora server's library, browsed from the desktop app, had the same problem at 500 (the server's page size); its grid now shows "Showing 500 of N" with "Load more", the total coming from the server's `POST /api/items/count` (same query, all pages). With a server too old to count, the grid offers "Load more" while pages come back full.
- **Measured.** `crates/kinora-db/tests/large_library.rs` writes 50 000 films into two libraries (with repeating titles) and checks that the count is right, that pages of 5000 sorted by title and by year list every film exactly once, and how long a page takes: about 45 ms for the first page of 200, 90 ms for the last and 7 ms for the count, in an unoptimised test build (0.6 s for the last page before the change below). The real-app E2E run adds 550 films to its library and checks the count in the header, "Showing 200 of N" at first, "Showing 400 of N" after scrolling, and the windowing below; then it serves the same library from `kinora-server` and checks 500 cards and all of them after "Load more".
- **Query plans.** `list_items` first picks the page's ids from the bare table (with the filters, sort, limit and offset) and only then works out the summary for those rows: posters, child and unwatched counts, progress, picture height. Before, SQLite worked all of that out for every row it sorted and skipped, so the last of 250 pages took 0.6 s; now it takes about 90 ms (debug build). Two indexes (`library_id, kind, sort_title, year` and `library_id, kind, year, sort_title`, migration 0011) let a single library's grid read its pages in title or year order straight off an index, with no sorting: the id step went from 13–55 ms to 2–4 ms in a measurement on 50 000 films.
- **Every sort reads off an index.** The tie-breakers a grid's sort adds now follow the sort's own direction (`i.sort_title DESC, i.year DESC, i.id DESC`), so one index serves both directions, read forwards or backwards; the old mixed order (`sort_title DESC, year ASC`) needed a sort, or a second index. Three indexes (migration 0013: `library_id, kind, added_at`, `…, rating, sort_title` and `…, season_number, COALESCE(disc_number, 1), episode_number, track_number, sort_title`) complete date added, rating and number; title and year already had one. A single library's grid with one kind now reads every page in either direction without sorting. Measured with the `sqlite3` command on 50 000 films, the page at offset 49 800 went from 46 ms to 3 ms sorted by date added and from 53 ms to 9 ms by rating; the first page is about 2 ms in every sort. `crates/kinora-db/src/query_plans.rs` runs `EXPLAIN QUERY PLAN` on the queries behind the grids, counts and search, over 5 100 items, and fails when one reads the whole `media_items` table or when a single library's grid sorts a page (it fails with the new indexes removed, and with the old tie-breaker order).
- **Still sorted.** "All libraries" (an `IN` over libraries), the movies view (movie and video), the home rows (several kinds, no library) and the last-played order (kept in `user_item_data`) merge or join several sources, so SQLite sorts the matches for a page; no index of `media_items` can order by another table's column. A filter with its own index (a year range, say) also makes SQLite choose between filtering and ordering, so the plan test checks only the unfiltered grid for sorting.
- **Smart lists.** A smart collection lists, and a smart playlist plays, at most 1000 items (`SMART_LIMIT`), so a broad rule cannot pull in the whole library at once. Their counts used to be the length of that capped list, so "1000 items" could mean 1000 or 40 000. The counts now come from `count_items` (within a limit written in the rules), and the collection or playlist page says when it shows only the first 1000 and that narrower rules show the rest. A collection tile no longer loads every match just to show four posters. `crates/kinora-db/tests/lists.rs` checks this with 1204 films, and the E2E run with 1056 films in the real app. Search had the same flaw: it showed the best 24 of each kind, and its header counted those. Global search (`SearchQuery`/`SearchResults` in `search.rs`) now returns a page per kind plus the whole match's total for each kind, from one full-text query. The rows are windowed per kind by rank, title and id, so walking the pages with `limit`/`offset` lists each match exactly once; the counts stay the same on every page. The search page shows "Show more" per group and asks for the next page of that group's kinds (the page number is the offset in units of 24). `crates/kinora-db/tests/search.rs` walks the pages of every kind and checks the counts and that no item repeats, `query_plans.rs` checks that the page and the count do not read the whole items table, and a Vitest test against the browser mock checks the pages and the "Show more" button. The real-app E2E run was not run here (no display).
- **Windowed grids.** A library grid (`VirtualMediaGrid`) keeps only the rows near the view in the page, four rows above and below it, however many items are loaded. The column count follows the same rule as the CSS `auto-fill` grid it replaces (minimum card width plus the gap), the row height is measured from a rendered card (and remeasured when it changes size), and a spacer gives the grid its full height, so the scroll bar and "Load more" stay where they were. Tab still walks every card: the browser scrolls a focused card into view, which renders the rows after it. The E2E run checks that the page holds fewer than 150 cards at every step while 556 films load, that the last film by title is shown at the bottom and the first is not, that the first is back at the top, and that focusing the last card in the page brings in the next rows; with the old grid the same run fails (556 cards in the page). A collection's page (up to 1000 items) and a Kinora server's library (pages of 500) use the same grid; the E2E run checks that 1056 films in a smart collection and 556 from a server keep fewer than 150 cards in the page and that scrolling reaches the end. Short grids (search groups, a person's films, a show's seasons) render every card. Screen readers see only the rendered cards; the "Showing n of total" line and the header count give the full size.
- **Deep pages continue after a key.** `ItemQuery.after_id` is the id of the last item of the page before it, and the next page starts after that item's sort key and id instead of skipping `OFFSET` rows. The sort's terms are compared as one row value (`(i.sort_title, COALESCE(i.year, …), i.id) > (?, ?, ?)`), which is a seek in title order and an index read in year, rating and number order; a term that can be missing is compared as the smallest value, exactly where SQLite already orders `NULL` (first ascending, last descending), so a library's order does not change. Migration `0015` rebuilds the four order indexes over those expressions; `query_plans.rs` checks that such a page still reads off an index in both directions. `OFFSET` still works for a page asked for by number, which the remote grids and the server's clients use; a page after an item that no longer exists is empty rather than the pages before it again. The desktop app's library grid asks with `after_id`. Measured by `crates/kinora-db/tests/large_library.rs` on 50 000 films: with pages of 200 the first page took 35 ms and the page at `OFFSET` 49 800 took 101 ms; with pages of 5 000, the first and last page took the same for every sort (206–255 ms in a debug build here), and walking the pages with `after_id` listed every film exactly once for all six sorts. Search, the smart lists, a show's episodes and the "All libraries", movies-view, home-row and last-played grids still load in pages that are sorted, and the real-app E2E run was not run here (this job has no display).


## TD-20 The media server on its own (Raspberry Pi)

- **Why.** `kinora-server` used the libraries the desktop app made and scanned. A Raspberry Pi (or a NAS) that serves the library has no desktop app, so the server now manages libraries itself: `add-library NAME --kind KIND FOLDER...`, `remove-library`, `list-libraries`, `scan [NAME]`, and `serve --scan-every MINUTES`, which scans at start and then on that schedule. They use the same scanner (`kinora_library::scan_library`), so NFO files, local artwork and thumbnails behave as in the app. `match [NAME] [--retry] [--language TAG]` and `serve --scan-every N --match` run the app's own matcher (`kinora_metadata::Matcher::match_library`) on items without metadata: TVmaze for shows and MusicBrainz for music without a key, TMDB for films with a key from `KINORA_TMDB_API_KEY` (an environment variable, never an argument, which other users could read in the process list; the service reads it from a root-only `EnvironmentFile`). The providers' rate limits apply as in the app. Tested against the real TVmaze in an opt-in test (a show, season and episode matched with overviews and a poster).
- **Local folders only.** The server adds absolute paths of existing folders (canonicalised, all checked before anything is created). Shares are mounted by the system (`/etc/fstab`, CIFS or NFS) and added by their mount point: a headless Pi has no keychain for the share's password, and the system's credentials file (root-only) is the usual place for it. A library the desktop app added on a share (`smb://…`) is skipped by the server's scans: without access to the share the scanner would find the folder unreachable and mark every file missing.
- **Encoding cap.** `--max-transcode-height N` caps the height of streams the server must encode (`Plan::capped`). Streams that are copied are not touched: copying 1080p costs a Pi almost nothing, while encoding it would not keep up. A Pi 4 has a hardware H.264 encoder (V4L2), which `--hw-encoder v4l2m2m` uses (TD-21; `packaging/raspberry-pi/hardware-encoder.conf` opens the video devices to the service); the Pi 5 has none.
- **Service.** `packaging/raspberry-pi/kinora-server.service` runs the server as a system user with its data in `/var/lib/kinora` (`StateDirectory`), on the LAN (`--allow-lan`, still refused until an administrator exists), with one encoding at a time at most 720 lines and an hourly scan. It is sandboxed: `ProtectSystem=strict` (only the data folder is writable), `ProtectHome=read-only`, no capabilities, `NoNewPrivileges`, private `/tmp` and devices, IPv4/IPv6/Unix sockets only.
- **Platforms.** 64-bit ARM Linux (`aarch64-unknown-linux-gnu`), as on Raspberry Pi OS 64-bit; the 32-bit OS is not built. It cross-compiles from x86-64 with `gcc-aarch64-linux-gnu` and arm64 OpenSSL and D-Bus packages (the network crate links both).
- **Tested.** `tests/cli.rs` drives the real binary on files made with ffmpeg: wrong kinds, relative paths, share URLs and missing folders are refused without creating anything; a scan finds the film; a share library is skipped and left alone; `serve --scan-every` scans at start; removing a library leaves the files; `list-users --json` and `list-libraries --json` print the same rows as JSON (a user, an empty list, a local folder and a folder on a share). `tests/transcode.rs` checks the cap through HLS (an encoded stream comes out at 480 lines with `--max-transcode-height 480`, an H.264 stream is still copied at 720). The server, database, library, media and core crates were built for aarch64 and their tests run under qemu-user, and CI builds and tests them on GitHub's ARM machines (`raspberry-pi` job, which keeps the binary as an artifact). The service's setup and exact command were run as its own user in a container: an administrator, a library, the scan at start, sign-in and a ranged stream over the LAN address, 401 without a token. `systemd-analyze verify` accepts the unit.
- **Not tested yet:** a real Raspberry Pi (speed of scanning and encoding included) and the unit under systemd itself, so the sandbox settings have not been seen working with ffmpeg.

## TD-21 Hardware video encoders

- **Choice.** `kinora-server serve --hw-encoder KIND` (or `KINORA_HW_ENCODER`): `none` (the default, libx264), `auto`, `vaapi` (or `vaapi:/dev/dri/renderDN`), `v4l2m2m`, `nvenc`, `qsv` or `videotoolbox`. `auto` tries, in order, VideoToolbox on macOS; each `/dev/dri/renderD*` with VAAPI and then V4L2 on Linux; NVENC and QSV on Linux and Windows. The default stays libx264 because a hardware encoder's output differs per driver and has not been seen on real hardware for most of these.
- **Trial first.** An encoder is used only after it encodes one second of `testsrc2` (720 lines, scaled to 480) through the same arguments a stream uses (`hwenc::trial`, 20 s limit). One that is not in this ffmpeg (`-encoders`), whose device is missing, or that fails is logged with ffmpeg's first line of complaint (the cause, such as "Cannot load libcuda.so.1") and skipped.
- **Fallback during a run.** If a session fails before its first segment with a hardware encoder, it is started again with libx264 and the transcoder switches to libx264 until the server restarts (`Transcoder::start`), so a driver that breaks later costs one slow start, not every stream. Copied streams never touch the encoder or its device.
- **Arguments.** VAAPI uploads frames as NV12 after scaling (`format=nv12,hwupload`, device with `-vaapi_device` before the input) at constant quality (`-qp 23`). NVENC uses `-cq 23` VBR with `-forced-idr 1`, QSV `-global_quality 23`; with a client's bitrate cap all of them use `-b:v` (¾ of the cap) with `-maxrate`. V4L2 and VideoToolbox need a bitrate: the cap, or by output height (1 Mbit/s up to 360 lines, 1.5 to 480, 3 to 720, 6 to 1080, else 10). Keyframes are still forced at every segment boundary.
- **Tested.** Unit tests check each encoder's arguments and the order of input options. With real ffmpeg: the trial passes libx264 and refuses a missing VAAPI device; `auto` on a machine without hardware encoders reports each one's reason (`Could not find a valid device`, `Cannot load libcuda.so.1`, `Error creating a MFX session`) and picks libx264; a session whose hardware encoder fails is restarted with libx264 and comes out at the requested height, and the server stays on libx264. `KINORA_TEST_HW_ENCODER=KIND` runs the same stream test on a real encoder without allowing the fallback. CI sets it to `videotoolbox` on macOS, where it passes on GitHub's Apple-silicon machines: `auto` picks `h264_videotoolbox`, and a 720-line source comes out as a 360-line H.264 HLS stream with no fallback.
- **Not tested yet:** VAAPI, NVENC, QSV and the Raspberry Pi 4's V4L2 encoder on real hardware.

## TD-22 Subtitle discovery

**Context.** Subtitles usually sit beside the video as separate files (`Film.sv.srt`,
`Film.en.forced.srt`), and every video in a folder is offered every file in it. A media folder
is untrusted input: it can hold any number of sidecars, and each one used to be read for each
video on every scan.

**Accepted names.** A subtitle belongs to a video when its name is the video's name, followed by
`.` and its tags, compared without case (`Film.SV.srt` is the Swedish subtitle of `Film.mkv`). A
file whose name starts the video's name without a `.` is not one of its subtitles.

| Part | Meaning |
| --- | --- |
| two or three ASCII letters (`sv`, `swe`, `eng`) | The language. The first one wins, so `Film.en.sv.srt` is English. Other lengths and non-letters (`2020`, `1080p`) are ignored. |
| `forced`, `foreign` | A forced subtitle. |
| `sdh`, `cc`, `hi`, `default` | Nothing: an SDH or closed-caption copy is an ordinary track of the same language. |
| anything else | Ignored, so `Film.2020.srt` is still a subtitle. |
| the extension | The format, lowercased, so `Film.SRT` is `srt`. |

**Limits.** Both are in `crates/kinora-media/src/subtitles.rs`:

| Limit | Value | Why |
| --- | --- | --- |
| Subtitle files looked at for one video (`MAX_SIDECARS`) | 1 000 | One video has a few dozen variants at most; a folder with thousands of sidecars must not make every scan of it slow. Only subtitle files count against the limit, so other files in the folder do not hide one. |
| Subtitles listed for one video (`MAX_SUBTITLES`) | 32 | Every subtitle is a row in `external_subtitles`; more than a few dozen languages, forced and SDH copies is not a real library. The first in path order are kept. |

The list is sorted by path before it is cut, so for a folder with at most 1 000 subtitle files
which subtitles are kept does not depend on the order the folder listing comes back in, and an
unchanged folder finds the same subtitles each scan. In a folder with more, which 1 000 are looked
at follows the listing order.

**Tested.** Table-driven tests in `crates/kinora-media/src/subtitles.rs`:
`hard_sidecar_names` (22 rows: `sv`, `swe`, `eng`, `forced`, `foreign`, `sdh`, `cc`, `hi` and
`default` tags, upper- and mixed-case names and extensions, a year and a resolution in the name,
a year in the title, dots in the title), `only_sidecars_of_that_video_are_found`, the two limits
(`at_most_max_sidecars_are_read`, `at_most_max_subtitles_are_listed`), a name that is not UTF-8
(read lossily, `a_name_that_is_not_utf8_is_read_lossily`, Unix only: Windows paths that are
not UTF-8 are not constructed there) and a path without a name
(`a_path_without_a_name_finds_nothing`); none panics. The tests run in the `kinora-media` suite,
which CI runs on every platform; the scan path that calls `find_for` is covered by the existing
`kinora-library` tests, not by a new one.

**Revisit if** a library needs more than 32 variants of one video, or ISO 639-1 codes are needed
(it currently accepts ISO 639-1 and 639-2 codes, but does not map one to the other).

## TD-23 WebDAV listings

**Context.** A `PROPFIND` answer is written by a server on the network, and the listing is what
a library scan imports. A server can be old, broken or hostile, and a folder can hold tens of
thousands of files.

**Limits.** In `crates/kinora-network/src/dav.rs`:

| Limit | Value | Why |
| --- | --- | --- |
| Answer read (`MAX_BODY`) | 8 MiB | A listing of 10 000 children is a few megabytes; an answer past this is refused with `Unreachable` instead of being held in memory, so a 2 GB answer is never read whole. The HTTP client's own 60 s timeout still applies. |
| Responses kept (`MAX_RESPONSES`) | 10 001 | 10 000 children plus the folder's own response, which every `PROPFIND` answer has. An answer with more is cut after the 10 001st, in document order. `children_of` also stops after 10 000 children (`MAX_CHILDREN`), so a listing never holds more than 10 000 children. |
| Parser input (`MAX_BODY`) | 8 MiB | `parse_multistatus` cuts its input, so a caller that passes a larger body (and a canned test) cannot make the parser slower than a linear pass over 8 MiB. It is also linear in the input, uses bounded memory and never panics: invalid UTF-8 is read lossily and broken or truncated XML keeps what was read. |

**Which children.** An `href` is accepted only when it is an absolute path (`/media/Movies/Heat.mkv`)
or an absolute `http(s)` URL; a relative `href`, a URL of another scheme (`ftp://…`, `file://…`)
and a URL naming no path are skipped. Its path is percent-decoded, and an `href` with a `.` or
`..` segment (also encoded, `%2E%2E`), a control character (`%00`, a tab) or an empty name is
skipped, so a name can never climb out of the folder or name a file without a name. Only the
direct children of the folder the listing asked for are kept (`children_of`): an `href` outside
it (`/media/Movies2/…`), several folders down (`/media/Movies/Sub/…`) or for the folder itself
is dropped, and the name is the last segment of the path below the folder. Named entities and
character references in an `href` are resolved (`&amp;`, `&#65;`), an unknown reference stays
as written (`&bogus;`) and an invalid character reference (`&#0;`) does not panic. A
response without an `href` element, or with an empty one, is skipped. The servers' own `propstat` rules
are unchanged: only a 2xx status counts, and a folder is a `<collection>`. WsgiDAV (paths
from the server root, an `ns0:` prefix), Apache `mod_dav` and Nextcloud (`D:` prefix, absolute
URLs, escaped `&`) are read.

**Tested.** Unit tests in `crates/kinora-network/src/dav.rs`:
`reads_multistatus_from_different_servers` (WsgiDAV and Apache/Nextcloud), a huge answer and
more responses than the cap (`a_huge_answer_is_cut_at_max_body`,
`more_than_max_responses_are_not_read`), 100 000 levels of nesting
(`deep_nesting_does_not_panic`), entity and character references
(`entity_references_in_hrefs`), odd `href`s (`odd_hrefs_are_skipped`: relative, another
scheme, no path, the root, `..` and `%2E%2E`, a tab and `%00`), an `href` outside the folder
and one several folders down (`only_direct_children_of_the_listed_folder_are_found`), more
children than the cap (`more_than_max_children_are_not_kept`), invalid
UTF-8 (`an_href_that_is_not_utf8_is_read_lossily`) and an answer over the body cap, once with
`Content-Length` and once chunked (`an_answer_over_the_body_cap_is_refused`,
`a_chunked_answer_over_the_body_cap_is_refused`), each against a loopback HTTP server; the
huge-body, response-cap and nesting tests have a 2 s bound. The real WsgiDAV test (`tests/webdav.rs`, run when
`KINORA_TEST_DAV` is set) is unchanged and was not run here (`KINORA_TEST_DAV` is not set).

**Revisit if** a library folder needs more than 10 000 children listed at once (then page the
listing instead of cutting it), or a server sends answers over 8 MiB with fewer entries.

## TD-24 DLNA answers

**Context.** An SSDP answer, a device description and a DIDL-Lite listing are written by a
device on the network, and browsing goes by what they say. A media server can be old, broken
or hostile, and its folders can hold tens of thousands of items.

**Limits.** In `crates/kinora-network/src/dlna.rs`:

| Limit | Value | Why |
| --- | --- | --- |
| Answer read (`MAX_BODY`) | 8 MiB | A description is a few kilobytes and a listing of 10 000 items a few megabytes; an answer past this is refused with `Unreachable` as it is read, so a 2 GB answer is never held in memory. The HTTP client's own 60 s timeout still applies. |
| Parser input (`MAX_BODY`) | 8 MiB | `parse_xml` cuts its input, so a caller (and a canned test) that passes a larger body cannot make the parser slower than one pass over 8 MiB. |
| Elements kept (`MAX_ELEMENTS`) | 50 000 | An entry takes four (`item`, `title`, `class`, `res`), so a full `MAX_ENTRIES` page fits. A file of tiny elements is cut there instead of growing the tree without end. |
| Nesting (`MAX_DEPTH`) | 32 | A description nests four levels and an entry three. The tree walk recurses, so a deeper tree is cut rather than overflowed. |
| Attributes kept (`MAX_ATTRS`) | 32 | A `res` element has eleven and an `item` four; the rest of a hostile element's attributes are dropped. |
| Entries kept (`MAX_ENTRIES`) | 10 000 | One folder is listed in full for the app; an answer with more is cut after the 10 000th entry, in document order. |
| Servers found (`MAX_SERVERS`) | 64 | A search stops after the 64th distinct description URL, so a network that floods answers cannot grow the list. |

**What is read.** Input past a cap is cut, like a truncated answer, so what was read is kept;
the parser never panics (invalid UTF-8 is read lossily), and it is linear in the bytes it
reads. An SSDP answer counts only when its first line is `HTTP/1.1 200` or `NOTIFY` and its
`LOCATION` is an `http://` URL on the address that sent the answer; a name (`nas.local`),
`https://`, another address or no `LOCATION` names nothing, and the first `LOCATION` counts.
Lines end with `\r\n` or a bare `\n`. A datagram arrives cut at the 2 048-byte receive
buffer, so a `LOCATION` past the first 2 048 bytes is lost.

A DIDL-Lite `container` or `item` needs a non-empty `id`; its title (the `id` when there is
none) is cut at 500 characters. A file must be an `http(s)` URL on the server's host or on a
private (local network) address, with a `protocolInfo` that starts `http-get:` or none; an item
without such a `res` is listed but not playable. A named or character reference is resolved
(`&amp;`, `&#65;`), and an invalid or unknown one stays as written (`&#0;`, `&bogus;`). A
description needs a `ContentDirectory` service whose `controlURL` is `http(s)` on the
description's own host.

**Tested.** Unit tests in `crates/kinora-network/src/dlna.rs`: a huge discovery answer and one
with thousands of `LOCATION` lines (`a_huge_discovery_answer_is_read_in_bounded_time`), odd
answers (`odd_discovery_answers_are_ignored`: a 404, `https://`, `file://`, no host, no colon,
no headers, invalid UTF-8 and an empty datagram), answers with bare `\n`
(`discovery_answers_with_bare_line_feeds_are_read`), a huge listing and a huge description
(`a_huge_listing_is_cut_at_max_body`, `a_huge_description_is_cut_at_max_body`), more entries
and more elements than the caps (`more_than_max_entries_are_not_kept`,
`more_than_max_elements_are_not_read`), more attributes than the cap
(`more_than_max_attributes_are_not_kept`), 100 000 levels of nesting
(`deep_nesting_does_not_panic`), truncated XML (`a_truncated_listing_keeps_what_was_read`,
`a_truncated_description_is_not_a_server`, `a_truncated_browse_answer_is_not_a_listing`),
items without a `res` (`items_without_a_res_element_are_not_playable`), file URLs of other
schemes (`file_urls_with_other_schemes_are_dropped`: `ftp://`, `file://`, `smb://`, `rtsp://`,
`javascript:` and `data:`, with `https://` kept), entity and character references
(`entity_references_in_titles`), a title that is not UTF-8
(`a_title_that_is_not_utf8_is_read_lossily`) and negative or too large durations
(`durations`, including `9223372036854775807:00:00`, which used to overflow). The tests for the
body, element, entry, attribute, nesting and duration caps and for bare line feeds fail with
their cap or fix removed (checked here); the huge-body, element, entry, nesting, description and
discovery tests finish within 2 s. The real minidlna test (`tests/dlna.rs`, run when
`KINORA_TEST_DLNA` is set) is unchanged and was not run here (`KINORA_TEST_DLNA` is not set).

**Revisit if** a server sends more than 10 000 entries in one page (then page the listing) or
legitimately over 8 MiB with fewer entries.

## TD-25 ffprobe answers

**Context.** `probe` runs `ffprobe` on a media file and parses its JSON answer into
`MediaProbe`. The file is untrusted input: a crafted or broken file (or a future
`ffprobe` build) can name any number of streams, tags and chapters, and can put negative
or absurd numbers in them. Every stream becomes a row in `media_streams`, so an answer
must not be able to grow the library without bound.

**Limits.** In `crates/kinora-media/src/probe.rs`:

| Limit | Value | Why |
| --- | --- | --- |
| Streams kept (`MAX_STREAMS`) | 128 | A real file has a few dozen streams at most (audio, subtitle and attachment tracks); the first in document order are kept. |
| Tags kept (`MAX_TAGS`) | 64 | The container and each stream keep the first 64 tags in document order; a real file has a few dozen (`title`, `artist`, `genre`, …). |
| Side-data blocks (`MAX_SIDE_DATA`) | 32 | HDR detection needs at most two (`DOVI configuration record`); the rest of a hostile list is skipped. |
| Chapters | None kept | The number is counted with `IgnoredAny`, so a long chapter list costs time in the answer but no memory. |

**What is read.** Past a cap the rest of the list is skipped, not cut out of the JSON, so
the fields after it are still read. An answer that is not UTF-8 is read lossily (a tag byte
that is not UTF-8 becomes `�`) instead of failing the whole parse. A duration that is
negative, `N/A`, `NaN` or too large for an `i64` (`1e308` seconds) is ignored; a bitrate,
width, height, channel count, sample rate or bit depth that is negative or zero is ignored;
and a frame rate that is zero, negative or not finite (`0/0`, `24000/0`, `1e308/1e-8`) is
ignored. An unknown codec name is kept as it is, an unknown `codec_type` is `data`, and a
`video` stream with `attached_pic` is an `attachment` (cover art), so it does not supply the
file's resolution. A stream without an `index` cannot be stored and is skipped instead of
failing the answer. JSON that cannot be read is `ProbeError::Parse`; the parser never panics
and is linear in the bytes it reads; serde_json's recursion limit cuts a deeply nested value
that is parsed, and a skipped one is walked without recursion. The subprocess output itself is
still read whole (`probe` captures what `ffprobe`
writes); the caps bound what is kept from it, not how many bytes the process may print.

**Tested.** Unit tests in `crates/kinora-media/src/probe.rs`:
`no_streams_or_format_is_an_empty_probe` (no streams and no format), more streams than the
cap (`more_than_max_streams_are_not_kept`, 20 000 streams within 2 s, with the fields after
the list still read), more tags than the cap for the container and a stream
(`more_than_max_tags_are_not_kept`), a Dolby Vision block past the side-data cap
(`more_than_max_side_data_is_not_kept`), a stream without an index
(`a_stream_without_an_index_is_skipped`), durations and bitrates
(`durations_and_bitrates_are_sane`), negative and huge sizes, sample rates and bit depths
(`negative_and_huge_numbers_are_ignored`), absurd frame rates
(`absurd_frame_rates_are_ignored`), cover art (`cover_art_is_an_attachment`), an unknown
codec (`an_unknown_codec_is_kept`) and malformed answers including a lone surrogate and
wrong types (`malformed_answers_are_errors`). An answer with invalid UTF-8 is read lossily
(`an_answer_that_is_not_utf8_is_read_lossily`); 100 000 levels of real nesting, read whole
when the value is skipped and an error from serde_json's recursion limit when it is parsed
(`deep_nesting_does_not_panic`, within 2 s), and 100 000 chapters counted within 2 s
(`a_huge_chapter_list_is_counted_without_being_kept`). `crates/kinora-library/src/scan.rs` has
`cover_art_is_not_the_main_video_stream`, which runs a parsed answer through the file record
so cover art does not set the file's width and height. The cap and sanitising tests fail
with the cap or fix removed (checked here); the huge-stream, nesting and chapter tests finish
within 2 s.

**Revisit if** a real file has more than 128 streams or 64 tags, or a future `ffprobe` needs
more side-data blocks than 32 for an HDR format.

## TD-26 Provider answers

**Context.** TMDB, TVmaze, MusicBrainz and the Cover Art Archive answer the
matching run, and a wrong answer (a captive portal, a proxy, a provider that
changed its API, a compromised mirror) is untrusted input. Every credit becomes a
row in `credits` and every genre a row in `item_genres`, so an answer must not be
able to grow either without bound, and it must never panic the matcher.

**Limits.** In `crates/kinora-metadata/src/lib.rs`:

| Limit | Value | Why |
| --- | --- | --- |
| Credits kept (`MAX_CREDITS`) | 100 | A film or show credits a few dozen people (TMDB's cast, capped at 30, plus the crew jobs Kinora keeps); the rest is dropped. |
| Genres kept (`MAX_GENRES`) | 20 | TMDB and TVmaze list at most a dozen genres; MusicBrainz keeps its five highest-counted, chosen without holding the whole list. |
| Search candidates (`MAX_CANDIDATES`) | 100 | One answer's result list, for "Fix match" and the automatic run; a page of results from each provider is far smaller. |
| Text kept (`MAX_TEXT`) | 4 096 characters | A title, overview, tagline, name or genre. The providers' longest overviews are a few kilobytes; text is trimmed and cut before it is copied, so a hostile answer is never held whole. TVmaze HTML summaries are stripped and then cut. |

A huge array is read through the cap: TMDB's cast stops at 30 and the crew and
creators share the credit budget (a creator is not prepended past it), so parsing
stays linear in the bytes it reads.

**What is read.** An answer that is not JSON is `MetadataError::Parse`. So is one
that is not the documented shape: a search without its result list (`results`,
`release-groups`, `artists`), or a details entry without an id (TMDB and TVmaze
ids are positive numbers, MusicBrainz ids are strings). An answer that cannot be
read says nothing about the item: the matcher leaves it `unmatched` (never
`failed`) and un-attempted, so the next run tries it again
(`Database::mark_unreadable_answer`), and a match the user picked stays
`manual`. A server error (a status other than 404 "not found") is treated the
same way for the item and recorded in the run's report, after up to two retries
with a wait (TD-29). A request that times out leaves the item unmatched the same
way and does not stop the run; a rejected key (401 or 403) and a network failure
leave the item as it was; the run stops on them, as before, so the user fixes the
key or the network first. Missing or mistyped
fields inside an entry drop that entry; an empty result list is a readable
answer with no match, which marks the item `failed` as before.

A malformed answer is not cached, because it is not JSON. An answer of the wrong
shape is valid JSON and is cached like any other, so the item is left unmatched
until its cache entry expires (7 days for a search, 14 for details) and the next
run tries again.

**Tested.** Unit tests in `tmdb.rs`, `tvmaze.rs` and `musicbrainz.rs`
(`hostile_answers_are_capped_and_never_panic`: 10 000 cast members, crew
entries, genres or results with megabytes of text, each parsed within 2 s;
`missing_fields_and_wrong_types_are_read_or_refused`) and in `lib.rs`
(`long_text_is_cut_at_the_cap`). `crates/kinora-metadata/tests/matching.rs`
runs a hostile TMDB answer through the matcher against the local mock:
`hostile_answers_do_not_panic_and_are_capped` stores exactly `MAX_CREDITS`
credits, `MAX_GENRES` genres and `MAX_TEXT` characters, and
`an_answer_that_cannot_be_read_leaves_the_item_unmatched` (malformed JSON, an
HTTP 500, a wrong result list and unreadable details leave the item unmatched
and retried, with the error in the report; a manual match is kept).
`crates/kinora-db/tests/metadata_store.rs` checks the status change.

**Revisit if** a real provider lists more than 100 credits (a long soap's cast),
over 20 genres for one item, or an overview over 4 096 characters.

## TD-27 Search folds the letters the tokenizer keeps

**Context.** `unicode61 remove_diacritics 2` folds an accented Latin letter by
decomposing it (`é` is `e` and an accent), but `æ`, `œ`, `ø`, `ß`, `þ`, `ð`,
`đ`, `ł`, `ħ` and the Turkish dotless `ı` are letters of their own with no
decomposition, so the tokenizer keeps them. A user who typed `soren` did not find
*Søren*, in global search or in a library grid.

**Choice.** Fold those letters to the Latin letters they stand for, on both sides
of the index:

- **The table.** `æ`→`ae`, `œ`→`oe`, `ø`→`o`, `ß`→`ss`, `þ`→`th`, `ð` and
  `đ`→`d`, `ł`→`l`, `ħ`→`h`, `ı`→`i`, in both cases (`Æ→Ae`) so an upper-case
  title folds too; the tokenizer then lower-cases the result.
- **The index.** `crates/kinora-db/migrations/0014_search_folds.sql` adds three
  virtual generated columns to `media_items` (`search_title`,
  `search_original_title`, `search_overview`) holding the folded text, and
  rebuilds `media_items_fts` over them with the same tokenizer, `bm25` weights
  and prefix queries. Its triggers insert and delete the folded columns, so every
  write path (scan, match, manual edit, organisation) keeps the index in step.
- **The query.** `browse::fold` applies the same table to each term in
  `fts_query`, so `Søren` typed with the letters as they are and `soren` reach
  the folded index.

**Why not fold only the query.** A query that only folds its own text cannot
find `soren` in an index that stores `søren`; the index has to hold the folded
text. Folding only the index would lose a query typed with the letters.

**Why not the tokenizer.** FTS5's `unicode61` has no option for these letters,
and SQLite cannot give a virtual table a custom tokenizer without loading an
extension at every connection.

**Cost.** The generated columns are virtual, so the migration stores no column
data and rewrites no item row: it drops and recreates the derived index and
rebuilds it from the generated text, once, on upgrade. The index itself is the
same size. Query plans are unchanged (`crates/kinora-db/src/query_plans.rs`).

**Tested.** `crates/kinora-db/tests/search.rs`:
`finds_titles_without_their_accents_or_case` (14 titles with the letters, each
found without them, with them and in upper case; the title has to be the only
result, so a fold that does not happen shows),
`folds_every_column_and_keeps_the_index_in_step_on_edit_and_delete` (title,
original title and overview; an edit and a delete with FTS5's `integrity-check`
clean after each, so a delete that does not pass the folded old text is caught),
`finds_a_title_with_a_capital_sharp_s` and
`a_query_with_a_letter_finds_a_title_without_it` (the other direction). `fold`
and `fts_query` also have unit tests in `lib.rs`. Three of the four fold tests
fail with the migration removed (the reversed one still passes, because the raw
title is plain ASCII), and all four fail with the query fold removed (checked
here).

## TD-28 Scanning symbolic links

**Context.** A library folder is untrusted input. `walkdir` with
`follow_links(true)` walked a link loop until the disk filled, followed a link
to a parent folder out of the library, and added a file outside the library
through a link, with nothing in the scan report to say what was left out.

**Choice.** `scan::walk` resolves links itself and reports every path it does
not follow, within fixed caps:

- **Inside only.** A link whose target canonicalises outside the library
  folder is skipped as `outside the library` and its target is never read. A
  link that cannot be resolved is `dangling`.
- **Once.** Links are resolved against the canonical library folder and mapped
  back into the folder's own form, so a link and the file or folder reached
  directly share one stored path (the database rows of an existing library do
  not move when the library folder is itself a link). A folder on the path
  that led to it is a `loop`; a folder or file already found is
  `already found` and adds no second row.
- **Bounded.** The walk enters at most 64 folders below the library folder
  (`MAX_DEPTH`; deeper folders are `too deep`), which also stops a chain of
  nested links that does not loop. Directory entries are sorted by name so
  the report is deterministic.
- **Reported.** `ScanReport.skipped` lists the first 100 skipped paths
  (`MAX_SKIPPED`) across the library, in each folder's path order, each with
  its reason.
  Settings adds "{n} paths skipped" to the last-scan summary and shows the
  paths and reasons in the existing "details" tooltip, next to unreadable
  files.

**Why not `walkdir`.** `follow_links(true)` has no way to reject a target
outside the root or to tell the caller which links were skipped, and the
caller cannot stop a loop before it repeats. Resolving each link is linear in
the number of entries and keeps the same stored-path form.

**Tested.** `crates/kinora-library/tests/scan.rs` (Unix only):
`symbolic_links_inside_a_folder_are_followed_once` makes two real media
files, a link to a folder followed first, a duplicate file link, a duplicate
folder link, a link to the root, a link to a file outside the library, a
link to the parent folder and a dangling link; two scans under a 30 s timeout
add 2 files, report each skipped path with its reason and add no second row.
`folders_below_max_depth_are_not_entered` makes 65 nested folders and adds
none, reporting `too deep`. `at_most_max_skipped_are_listed` makes 110
dangling links and lists 100. The Windows tests are skipped because creating
links there needs a privilege the job does not have.

## TD-29 A provider that answers slowly or with errors

**Context.** A matching run asks TMDB, TVmaze, MusicBrainz and the Cover Art
Archive one request at a time. A service can answer "too many requests" (429),
fail (any 5xx) or accept the connection and then not answer at all. Stopping
the whole run at the first of these lost every later item to one slow
service, and retrying without a pause sent more requests into a service that
was already busy.

**Choice.** In `crates/kinora-metadata/src/http.rs`:

- **Retry with a wait.** A 429 or any 5xx answer is retried at most twice
  (`MAX_RETRIES`). The wait is the `Retry-After` header in seconds, clamped
  to 30 s (`MAX_BACKOFF`), or 2 s (`DEFAULT_BACKOFF`) when it is missing or
  not a number. The header's HTTP-date form is not read; it falls back to the
  2 s wait, which is enough for these services.
- **Through the shared limiter.** The wait is set on the provider's
  `RateLimiter` (`back_off`), not slept in the request, so every other
  lookup of the same service waits too: a burst of items never reaches a
  service that has just refused one. `acquire` takes its slot under the lock
  and sleeps outside it, so a running lookup can hold the service back
  without waiting for the one in front of it.
- **A timeout is not an outage.** The client stops a request after 20 s
  (`REQUEST_TIMEOUT`) and reports `MetadataError::Timeout`; a refused
  connection or a send that fails is still `MetadataError::Network`. A
  timeout leaves the item `unmatched` and un-attempted (never `failed`), like
  an unreadable answer (TD-26), and the run records it and goes on with the
  next item, so the other providers still match theirs and the next run
  tries it again. A rejected key (401 or 403) and a network failure still
  stop the run.
- `Http::with_timeout` changes the request timeout, for the tests only; the
  app always uses 20 s.

**Why not stop the run on any error.** One slow or busy provider costs the
whole library its metadata, and the user sees nothing matched until they run
it again. Why not retry forever or without a cap: a service that is down
would be asked for every item, and a hostile `Retry-After` (hours) would stall
the run.

**Tested.** `http.rs`: `back_off_holds_every_lookup_of_that_service` (a
paused clock: a 5 s back off makes the next acquire wait 4 s or more) and
the existing `limiter_spaces_requests`. `crates/kinora-metadata/tests/matching.rs`,
against the local mock: `a_429_or_5xx_answer_is_waited_for_and_retried` answers
a TMDB search with 429 `Retry-After: 1`, then 500, then the recorded answer;
the search makes 3 requests, waits at least 3 s and returns the candidates.
`a_timeout_leaves_the_item_unmatched_and_does_not_stop_the_run` puts a film
whose TMDB never answers and a song in one library: the song is matched by
MusicBrainz in the same run, the film is reported once and stays `unmatched`
(not `failed`), and the next run tries it again. The real services were not
run here (no network).

**Revisit if** a real provider limits for longer than 30 s, needs more than
two retries, or sends `Retry-After` only as an HTTP date.

## TD-30 Watch history export

**Context.** Settings → Data & backup writes the whole watch history to a file
the user picks: CSV for a spreadsheet, JSON for a script. Titles and locations
come from media files, which are untrusted input. A name can hold a comma, a
quote or a line break, which breaks a CSV row for a reader that does not
follow the quoting, or start with `=`, `+`, `-` or `@`, which a spreadsheet
runs as a formula — CSV injection, where a file name such as
`=HYPERLINK(...)` becomes a live link or a command in the sheet.

**Choice.** `history_csv` in `src-tauri/src/commands/app.rs` writes RFC 4180:
CRLF line ends, a header row, and every text field (title and location)
quoted, with `"` written twice. A text value a spreadsheet would run as a
formula gets a leading apostrophe, which the sheet shows as text: one starting
with `=`, `+`, `-` or `@`, one starting with one of them after spaces, and one
starting with a tab or a line break (some spreadsheets strip those before they
look for a formula). The apostrophe stays part of the cell on purpose: the file
is for viewing, and the value reads back with it.

Numbers (`position_seconds`, `duration_seconds`) are seconds with one decimal,
empty when unknown. `started` and `ended` are RFC 3339 UTC times, `ended`
empty for a session still running, and `completed` is `true` or `false`. The
JSON file is the same rows as `serde_json` writes them, with the camelCase
names the interface uses (`startedAt`, `durationMs`, …), read back by
`HistoryEntry`'s `Deserialize`.

**Tested.** Unit tests in `commands::app` read the CSV back with a small RFC
4180 reader (`read_csv`): `csv_keeps_commas_quotes_and_line_breaks_in_their_field`
writes seven titles — a comma, quotes, a CRLF, an LF, non-ASCII letters,
leading spaces and an empty one — and every row still has its seven fields with
the title and location unchanged; `a_value_a_spreadsheet_would_run_is_written_as_text`
puts nine dangerous values in the title and in the location and finds the
apostrophe on all of them, while five harmless ones (including one already
starting with `'`) are left alone. The second test fails with the earlier
`starts_with(['=', '+', '-', '@'])` check: `" =1+1"` was written as a formula
(checked here). `history_json_reads_back_with_serde_json` round-trips two
entries, one with every optional field missing, through `serde_json`. The file
chooser and the toast were not run here (no display).

**Revisit if** a spreadsheet still runs a value as a formula after the
apostrophe, or a user needs the unmodified value in the cell (an export
option that leaves the apostrophe out).

## TD-31 Artwork files beside the media

**Context.** Artwork beside a film or an album (`poster.jpg`, `folder.jpg`,
`fanart.jpg`, `<file>-poster.jpg` and the like) is untrusted input like the
NFO files and the subtitle lists (TD-22 to TD-25). A library folder can hold
a 2 GB `poster.jpg`, an empty file, a text file with an image name, a folder
with that name, or thousands of `*-poster.jpg` files. Copying a 2 GB file
into the artwork cache filled the data directory, and indexing a huge folder
read every entry in it.

**Choice.** In `crates/kinora-library/src/artwork.rs`:

- **Size.** An image is used only when it holds between 1 byte and 32 MiB
  (`MAX_ARTWORK_BYTES`). The copy into the cache reads at most one byte more
  than the cap (`copy_capped`), so a file that grows after it was listed is
  refused instead of filling the disk. The copy is written under a `.part`
  name and renamed when it is complete, so a refused copy never replaces the
  image stored before, and the partial file is removed.
- **Count.** At most 5 000 entries of one folder are looked at
  (`MAX_FILES_PER_FOLDER`); past that the rest of the folder is not read.
  Which images are found past the cap follows the order `read_dir` returns
  and is not defined; below the cap the folder's order does not matter.
  A folder with more entries than that is not a film's or an album's folder.
- **Real images.** A file is used only when it is a regular file (not a
  folder or a device) and its first 12 bytes are a JPEG, PNG or WebP header.
  A text file named `poster.jpg` is ignored, and the next name looked for
  (`folder.jpg`) is used instead.

**Why not the extension alone.** A text file, an HTML error page or a
thumbnail cache saved as `poster.jpg` would be copied into the cache and
shown as a broken image. The header is cheap to read and is only read for
files that already have an image name.

**Tested.** Unit tests in `artwork.rs`: `hostile_files_beside_a_movie_are_not_artwork`
(an empty file, a text file, a folder and a 2 GB sparse file with a JPEG
header), `a_real_image_wins_over_a_hostile_one_with_a_better_name`
(`folder.jpg` used when `poster.jpg` is text), `an_image_at_the_size_cap_is_used_and_one_over_it_is_not`,
`at_most_max_files_per_folder_are_looked_at` (5 100 images, 5 000 indexed),
`copying_stops_at_the_size_cap` (a sparse file one byte over the cap:
`InvalidData`, no destination and no `.part` left) and `a_small_image_is_copied_whole`.
Each fails with its own cap removed here.

**Revisit if** a real poster is larger than 32 MiB, or a library keeps more
than 5 000 files in one folder and its artwork is missed.

## TD-32 Answers from a Kinora server

**Context.** The desktop app reads answers from a Kinora server it is signed
in to (`kinora-network::kinora`), and the server it talks to is only as
trusted as the address the user typed. A server, or something answering in
its place, can return a JSON list of millions of entries, a single value of
many megabytes, a thousand levels of nesting, a missing or wrongly typed
field, invalid UTF-8, or an `error` text of a megabyte. The client already
read at most 32 MiB of a JSON answer (`MAX_JSON`) and 64 KiB of an error
answer, but it kept and returned everything that parsed, and it showed a
server's error text as it came.

**Choice.** In `crates/kinora-network/src/kinora.rs`:

- **Values.** An answer is kept only when it holds at most 500 000 JSON
  values in all (objects, arrays, strings, numbers, booleans and nulls),
  counted by `bounded`. A page holds at most 500 item summaries of a few
  dozen fields each, so a real answer stays far below the cap. A larger
  answer is refused with `the server's answer is too large`, the same error
  `read_limited` gives for a body over the size cap.
- **Strings.** No string and no object key over 1 MiB (`MAX_STRING`). A
  title, an overview or a path is far shorter; a value of many megabytes is
  not shown or stored.
- **Nesting.** No more than 32 levels (`MAX_DEPTH`). `serde_json` itself
  gives up past 128 levels with a parse error; the lower cap is explicit,
  and the same depth guard stops `bounded`'s own recursion, so a hostile
  answer cannot overflow the call stack.
- **Error text.** A server's `error` field becomes one line of at most 200
  characters (`MAX_MESSAGE_CHARS`): control characters become spaces and a
  cut text ends with `…`. An answer without a usable `error` string (a wrong
  type, invalid UTF-8, too large, or not JSON) falls back to the HTTP status,
  as before, so the error message stays readable.
- **Account name.** A sign-in answer's `user.name` keeps at most 64
  characters (`MAX_NAME_CHARS`, the server's own limit) and falls back to the
  typed name when it is missing or not a string. The token's rules are
  unchanged: a non-empty string of at most 128 bytes.
- **File transfers.** A `206` answer is kept only when its `Content-Range`
  starts at the byte asked for and its end is inside the file the server
  names; a missing or malformed range is refused with `the server sent
  part of the file without saying which part`. The body must be exactly
  the range's length and reach the size the server announced; a longer or
  shorter body fails the download, and the `.part` file keeps the bytes
  that did arrive so the next try resumes from them.

**Tested.** Fifteen tests in `crates/kinora-network/tests/kinora_answers.rs`
against a canned loopback server: a 500 001-value list, a 1 MiB + 1 byte
string, 100 levels of nesting (the value cap) and 100 000 levels (the parse
limit), each refused without a panic; 500 items kept; invalid UTF-8 refused;
missing fields and wrong types passed through; a health answer that is not
Kinora and a login without a token (also a wrong type, an empty token and a
129-byte token) giving readable errors; a 10 000-character `user.name` cut to
64; a 60 000-character error shortened to one line, with a newline and a
tab in one becoming spaces; and file transfers whose `206` range starts
elsewhere, is missing or malformed, and one that names the bytes that
follow. Each of the three caps fails its own tests with the cap removed
here: the value and string checks in `bounded`, `one_line` and the name
cut. `src-tauri/src/downloads.rs` covers what a broken transfer leaves
behind (failed, never done, with the `.part` kept) against a canned
loopback server.

**Revisit if** a real server returns a page with more values than the cap
(a much larger page size), or a legitimate field longer than 1 MiB.

## TD-33 Regrouping items and deleting a library

**Choice.** A merge, a split, a move and the deletion of a library each run
in one transaction. In a merge the target keeps its own title, details,
artwork and locked fields; the source gives its files, watch state and list
entries. Seasons merge only with a season of the same number, since their
episodes would otherwise change number. Deleting a library removes resume
points for its files for every account, and people and genres nothing else
uses. Watch history is a log of what was played, so its rows stay, with
their links cleared.

**Tested.** `crates/kinora-db/tests/organise.rs` (with a rescan after each
case that must change nothing) and `tests/delete_library.rs`.

**Revisit if** users ask for watch state to return when a deleted library is
added again.

## TD-34 Settings with a bad value

**Choice.** Saving is strict: a value out of range is refused. Loading is
lenient: each field that has the wrong type or is out of range takes its
default and is logged, and the rest is kept. Both use one list of ranges,
`problems()` in `crates/kinora-core/src/settings.rs`. A section used to be
dropped whole for one bad field.

**Tested.** `a_bad_field_takes_its_default_and_the_rest_is_kept`,
`loading_always_gives_valid_settings` and, through the database,
`one_bad_field_does_not_lose_the_others`.

## TD-35 Comparing titles, and which show is which

**Choice.** Titles are compared without accents, punctuation, spaces or a
leading article, with number words and Roman numerals as digits. Two titles
with different numbers in them never score above 0.6, below what an
automatic match needs. A show is identified by its title and year: the same
title more than a year apart is another show. A country in the folder name
(`The Office (US)`) is part of the show's name and is compared with the
country the provider gives; when nothing is found, the search is repeated
without it.

In a library scanned before this change, new files under a folder such as
`The Office US` go to a show named `The Office (US)`, not to an existing one
named `The Office`. Merging the two puts it right and holds.

**Tested.** Table tests in `normalize.rs` and `identify.rs`, and the
acceptance tests: 115 of 115 films and 71 of 72 shows (98.6 %) against local
mocks, no wrong match. The real services were not measured.

**Revisit if** the real services show another rate.

## TD-36 Ranges and transcoding in the media server

**Choice.** The server reads the `Range` header itself, once, before it
knows whether the file is local or on a share, and passes one plain range
on. A header that is not a byte range, or has several, is ignored, which
RFC 9110 allows; a number too large for 64 bits counts as past the end.

A transcoding session ends, with ffmpeg killed before its folder is removed,
when the client stops it, after the idle timeout, when the client hangs up
before the first segment is there, and when the server stops.

**Tested.** One table of headers against a local file, Samba and WebDAV
(`tests/ranges/mod.rs`; the shares only where the test servers run), and
four tests that look for the ffmpeg process and the folder
(`tests/transcode.rs`).

**Revisit if** a player asks for several ranges at once.

## TD-37 Playlist files that read back the same

**Choice.** M3U is a line format, so a path that a line cannot hold (line
breaks, surrounding spaces) is written as a `file://` address, and a
relative name that starts with `#` as `./#name`. Titles become one line.
On import an `smb://` address is accepted only when it is a file the library
already has: a playlist file from elsewhere cannot make Kinora contact a
server of its choice.

**Tested.** Round trips in `crates/kinora-core/src/m3u.rs`.

## TD-38 Rules of smart lists

**Choice.** The backend checks the rules when a smart list is saved: no
unknown rule, at least one rule, years from 1800 to 2200 in order, a limit
of at most 1000. Rules saved earlier are still read as they are, so an old
list keeps working until it is edited. The messages are fixed texts, which
the interface translates (`src/lib/errors.ts`); a test reads them from the
Rust source, so a new one cannot be left untranslated.

**Tested.** `rules_that_cannot_be_meant_are_refused` in
`crates/kinora-db/tests/lists.rs` and `src/components/Lists.test.tsx`.

## TD-39 A page that could not be loaded

**Choice.** Pages load with `useLoad` (`src/hooks/useLoad.ts`), which keeps a
failure for the page to show, and show it with `ErrorState`: the reason and
"Try again". An empty page and a page that failed used to look the same.
What was already on screen stays when a later reload fails. An answer of
kind `not_found` is not a failure: the page says that the item is gone.

**Tested.** `src/pages/errors.test.tsx` and `src/pages/empty.test.tsx` open
the app's real routes in both languages, and fail for a route without a
case.

## TD-40 Parts in film titles

**Context.** hunch leaves `Part Two` or `Part II` out of a title. The first
measurement against the real TMDB matched `Dune.Part.Two.2024` to another
film, "The Dune" (2025), and `The Godfather Part II.mkv`, without a year,
was the same item as the first film.

**Choice.** A part that follows the title directly, as a word and a number
of their own (digits, Roman or in words), belongs to the title. A part after
the year (`Gladiator (2000) part1`), written as one word (`part1`, `pt2`,
`cd1`), or in a folder that names the film and its year without a part, is a
piece of one film. Two pieces named `Film Part 1` and `Film Part 2` with
neither a year nor such a folder become two films: a wrong film is worse
than an item to merge.

**Tested.** `a_part_in_the_title_is_another_film_and_a_piece_of_a_file_is_not`
in `crates/kinora-media/src/identify.rs`, and 130 films in
`crates/kinora-metadata/tests/acceptance.rs`, against the mock in CI and
against the real TMDB with
`KINORA_TMDB_KEY=... cargo test -p kinora-metadata --test acceptance -- --ignored --nocapture`.

## TD-41 Windows installer

**Context.** Windows has neither libmpv nor ffmpeg, and there is no system
package manager to leave them to.

**Choice.** One NSIS setup program (about 100 MB) with libmpv, ffmpeg,
ffprobe and the Vulkan loader inside; libmpv does not load without the last,
and a computer without a graphics driver lacks it.
`scripts/windows-dependencies.sh` fetches fixed versions and checks their
SHA-256. It installs for one user, without administrator rights. The ffmpeg
and libmpv builds are GPL; `licenses/THIRD-PARTY.txt` in the package says what
they are and where their source is. It is **not signed**, so SmartScreen warns
until there is a certificate.

**Paths.** `std::fs::canonicalize` answers `\\?\C:\...` on Windows, and the
player and the library then named the same file differently.
`kinora_core::paths::canonical` gives the plain form, and is used instead.

**Tested.** `windows-package` in CI builds it and runs the playback tests with
its libmpv. `windows-app.yml` installs it on a machine that did not build it
and drives the app through WebView2's debugging port
(`scripts/windows-app-test.mjs`), then uninstalls it. The port is opened by
that machine's registry, never by Kinora: a WebView2 app run as administrator
did not take it from the environment variable. The workflow can be started by
hand with the number of an earlier run.
Not tested: a computer with sound and a graphics card, embedded video, and a
computer where the installer has to fetch WebView2 first.

## TD-42 Android

**Choice.** The same application, built with Tauri for Android: the Rust
crates, the interface and the database are those of the desktop. Not a second
app in Kotlin, which would have had to repeat the scanner, the metadata and the
network sources. The Kotlin part (about 600 lines) does what only Android can:
the surface, the media session, permissions, documents of other apps and the
keystore. Rust and Kotlin talk through one JSON function in each direction
(`src-tauri/src/android.rs`, `Bridge.kt`).

**Video.** mpv draws into a `SurfaceView` that lies under the page, and the
Now playing page is see-through while a film shows. The surface comes and goes
with the app; without it the sound goes on. mpv decodes with
`mediacodec-copy`: the phone's own decoders, with each picture copied out, so
that the decoder never lacks room. The setting "Automatic, all decoders" tries
the pictures without a copy (`mediacodec`) first. Software comes last.

FFmpeg waits without an end for a decoder that answers nothing, and mpv and the
whole app with it. mpv starts the decoder again and empties it at once whenever
its video output changes, and the emulators' decoder does not always survive
that. So Kinora lets go of the video track before the surface changes and takes
it back after (`Player::hide_video`), which also saves the phone from decoding
a film that nobody sees.

**libmpv and FFmpeg.** libmpv comes ready-made (`dev.jdtech.mpv:libmpv`), with
a fixed version and checksum. It has no encoders, so screenshots are written by
Kinora (`crates/kinora-playback/src/frame.rs`). A scan runs `ffprobe` and
`ffmpeg` as programs, and Android lets an app run programs from its library
folder only: they are built by `scripts/android-dependencies.sh` and named
`libffprobe.so` and `libffmpeg.so`.

**Files.** Android's own picker gives access to single documents, not to the
subtitles and artwork beside them, and a library has to be scanned again
later. Kinora therefore asks for "all files access", when a file or folder is
first chosen, and has its own picker, which shows shared storage and nothing
else. Google Play accepts that permission from few kinds of apps, so the app is
published as an `.apk` on GitHub.

**Passwords** are encrypted with a key in the phone's keystore; the `keyring`
crate has nothing for Android. Android's own backup is off for the app.

**Signing.** Android takes an update only with the same key as before. CI builds
unsigned packages, tests them with a throwaway key, and never has the real
one; releases are signed in a job that waits for the owner's approval
([docs/RELEASING.md](docs/RELEASING.md)).

**Television.** The same package again: it is listed on a TV's home screen, and
the page is told that it is on one (`window.__KINORA_TV__`). A WebView moves
the focus badly by itself, so `src/lib/remote.ts` chooses the nearest control in
the direction of the arrow. Many TV boxes run 32-bit Android on a 64-bit
processor, which is what the `armeabi-v7a` package is for. Its C code is compiled
without NEON (`.cargo/config.toml`), as Rust's is: with it, SQLite lost the default
value of a column in the emulator of Android 16, and no film could be saved. The
very same test program passed on Android 14 and in QEMU, so the fault is in how
that emulator translates 32-bit ARM.

**Starting programs.** In the emulator with the package for phones, a new process
now and then stopped before it became `ffprobe`, and the scan waited for it
without an end. Why is not known; it has only been seen where ARM code is
translated. `crates/kinora-media/src/start.rs` ends such a process and starts
the program again. Android hides an app's processes even from the app itself,
unless they may be dumped, so the app opens itself while a program starts.

**Tested.** `android-app.yml` installs the packages in emulators and uses them
(`scripts/android-app-test.mjs`): phones with Android 14, x86_64 and arm64, a
tablet with Android 16, and TVs by the keys of a remote control alone: Android
16 with x86_64, Android 14 and 16 with 32-bit ARM. The film has to be on the screen, not only in
the player: both looked right once while the page covered it. The WebView of the
emulator with Android 11 is too old for the page, so there it checks that Kinora
says so, a scan and playback. ARM code is translated in all of these emulators.
`src/phone.test.tsx` and `src/tv.test.tsx` test the interface. Not tested: a real
phone or TV, their hardware decoders, HDR, surround sound, Bluetooth and calls.

## TD-43 Open Streams inside the app

**Choice.** The app has a copy of the Open Streams plugin in it
(`plugins/open-streams`), and the Streams page installs it with one button. Before,
it was a zip to download and unpack into a folder, which on a phone takes a file
manager and access to all files; whoever had not done it was told to start a
server in a terminal. It is not installed by itself: a stream script is not
sandboxed and BitTorrent shows the user's address to others, so the page says so
and the user presses the button. The add-on over HTTP is still there, behind
"Use an add-on on your network instead".

**Not downloaded instead.** A download from GitHub would bring new versions
sooner, but needs a checksum in the app or trust in whatever is there, and fails
where GitHub is not reached. The copy is taken with
`scripts/update-open-streams.sh`; the page offers it as an update when it is
newer than the one installed, and never replaces a newer one with it.

**The script comes from the app, not from a string.** The page used to run it
with `new Function`, which `'unsafe-eval'` in `default-src` was meant to allow.
Tauri adds a `script-src` with the hashes of the page's own scripts, and that one
counts instead, so no built app ran a stream plugin; only the development server,
which sends no policy, did. `'unsafe-eval'` in `script-src` would have let any
string in the page become code. The app serves the scripts of running stream
plugins at `kinora-plugin:` instead, and the policy names that. `e2e/csp.mjs` and
the Android test run Open Streams under the real policy.

**Torrents after a restart.** librqbit treats files that are already there as an
error unless it may overwrite them. It checks what they hold first, so a film
begun before a restart goes on from what was downloaded.

**Only the chosen film.** A torrent can hold many films, and a phone has little
room and maybe a paid connection. The list of files is read first, and the
torrent is then added for the chosen one alone. Another film of the same torrent
replaces it as the chosen one; what is already there stays. The others get at
most the part of a piece they share with it.

## TD-44 Cast handoff and playback identity

The receiver owns the playhead while casting. Only its FINISHED message for the
current media session signals natural completion. Kinora stops the paused local
decoder and uses its normal end handler to save history once. Explicit Stop,
connection loss and a different receiver session must leave autoplay disarmed.
A new episode starts paused locally until the receiver accepts it.

The sender reloads a subtitle selection at the current position. This also
works for embedded text that FFmpeg must extract while generating HLS.
A preference across episodes stores language and track flags, because IDs can
change between files. Existing checkpoints take priority. Neither the local
startup measurements nor the preferences need a media URL.
