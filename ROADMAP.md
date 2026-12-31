# Roadmap

[Färdplan på svenska för v3.0.0 till v4.0.0](ROADMAP.sv.md#från-v300-till-v400)

## From 3.0.0 to 4.0.0

[3.0.0](docs/releases/v3.0.0.md) lets a viewer continue on another screen.
For 4.0, pressing **Play** once should find the right episode, cut, scene,
audio and subtitles, even after a link expires. Start with stability, then
reuse source selection from 3.2 on the new home screen. Keep Kinora open
source, ad-free and usable locally without an account or a home server.
Online services and sync remain optional. All milestones can be tested
with software, emulators and simulated receivers.

[3.1 and 3.2 development measurements and test cases (Swedish)](docs/V3_1_3_2_VALIDATION.sv.md)

[Verification steps and results for 3.3 through 3.9 (Swedish)](docs/V3_3_3_9_VALIDATION.sv.md)

| Proposed version | What to build and verify |
| --- | --- |
| 3.1 | Measure startup and memory, bound artwork and metadata caches and avoid duplicate work. Investigate the [delay at 42:08](docs/V3_VALIDATION.sv.md#uppföljning-inför-v300), repeat the hour-long Cast test, recover from transient errors within a retry budget and export anonymous diagnostics. Follow up on device reports. |
| 3.2 | Offer Play or Resume and keep manual selection. Rank compatible sources using verified RD+, resolution, size, languages, HDR, Dolby Vision, surround and past successes. Explain the choice. Retry only an allowed source for the same episode and cut. Preserve position and languages. Never silently switch from RD+ to public peer sharing. Test cancellation, manual overrides and profile isolation. |
| 3.3 | Combine local, server and Streams titles in one home screen with featured artwork and configurable rows for Continue watching, Up next, followed shows, trending titles, local recommendations, recent additions and My list. Keep local rows usable offline. |
| 3.4 | Follow shows with a calendar, optional alerts, season refresh, remaining episode counts, spoiler controls, an illustrated next-episode countdown and optional automatic intro skipping. |
| 3.5 | Match and sync subtitles from selected providers. Offer optional Swedish translation, dual subtitles, styling, per-show language choices, dialogue boost and night mode. Burn in image subtitles for server Cast. |
| 3.6 | Evaluate a custom Cast Web Receiver with loading artwork, track switching, intro and credits controls, adaptive quality, receiver capabilities, prefetch and reconnection. It needs Google registration and HTTPS hosting. Keep the existing receiver as a fallback. |
| 3.7 | Add web administration for permissions, sessions and resource use, Docker Compose, optional updates and scheduled backups. Expose QSV, NVENC and AMD VA-API controls. Require separate revocable authorization for server RD+ renewal and unattended episode changes. |
| 3.8 | Improve Android TV and Google TV focus, poster sizing and remote navigation. Add a collapsible sidebar, voice search, Watch Next, optional previews, refresh rate and HDR/audio matching, and QR pairing for phone control. |
| 3.9 | Recommend related titles locally. Personalize home screens and offer profile PINs. Add optional Trakt and AniList connections, web playback and shared viewing rooms in Kinora Server. Keep the existing app platforms. |
| 4.0 | Start a new episode on TV in one press with the right quality and languages. Honor intro and data preferences, prepare the next episode, turn off the TV and continue on the phone at the same second. Recover from an expired link. Repeat with a second profile. |

### Performance targets for 4.0

[4.0.0 measurements, limitations and reproducible checks (Swedish)](docs/V4_VALIDATION.sv.md)

Measure cold start to a usable home screen (under 2 s), cached search
(0.3 s) and first usable online result (1.5 s). Target the first decoded
frame in under 3 s for verified RD+, 8 s for a well-seeded torrent, 4 s
for resume at 29 minutes or compatible Cast and 2 s for a prepared next
episode. Aim for sync in under 3 s between connected clients and recovery
in under 5 s after connectivity returns.

Record machine, media, network, cache state and source. Report median,
95th percentile and failures over at least 20 attempts per case. Separate
simulations from live services. These are controlled test targets.
See the [detailed plan and acceptance scenarios](ROADMAP.sv.md#från-v300-till-v400).

## Priorities for 2.0 through 3.0

Release checks can run in software, emulators or virtual machines.
Testing on physical devices is optional for every milestone.

Use the [test film and simulated Cast receiver](docs/CAST.md#local-startup-and-interruption-tests-for-20)
to start from the beginning and resume at 12 and 29 minutes, both paused
and playing. Check the first decoded frame, audio and subtitles. Exercise
HTTPS, Real-Debrid and a well-seeded torrent as well.

| Proposed version | Goal |
| --- | --- |
| 2.0 | Resume the correct episode and edition across sources. Keep audio and subtitle preferences, explain delays and recover from interruptions. |
| 2.1 | Start the next unwatched episode from the series card with the same receiver and languages. |
| 2.2 | Explain source selection and prepare the next episode within the viewer's mobile data limit. |
| 2.3 | Queue offline episodes with the selected audio and subtitles. Recover interrupted downloads and preserve watch progress. |
| 2.4 | Continue across paired devices. Handle conflicting offline progress and keep profiles separate. |
| 2.5 | Serve local files, [RD+ and public torrents](docs/USER_GUIDE.md#rd-and-public-torrents-through-the-home-server) from a paired home server and test quality changes under simulated network limits. Keep phone-based casting available. |
| 2.6 | Test an hour of Cast playback, resume accuracy and recovery from network interruptions with both sender and server delivery. |
| 2.7 | Show usable sources as they arrive, refresh expired RD+ links and switch stalled torrents without losing the episode or position. |
| 2.8 | Keep server playback running with the phone app closed. Rejoin as a remote and support external subtitles and audio delay. |
| 2.9 | Sync the queue and language preferences per profile, reconcile offline changes and verify upgrades from 2.5.0. |
| 3.0 | Start in an Android emulator, switch to a simulated Cast receiver at 12 minutes and continue on Linux at 29 minutes. Recover from a brief outage, switch sources and play the next episode with the same profile, queue and languages. |

See the [2.6–3.0 acceptance tests](ROADMAP.sv.md#plan-för-v26-till-v30) and [2.6–2.7 development results](docs/V2_VALIDATION.sv.md#v26-och-v27-i-utvecklingsgrenen) in Swedish.

For 2.0, aim for a first decoded frame within one second of the saved
scene. Measure from the start of the Cast connection to frame decode on
the simulated receiver. Allow five seconds for compatible H.264 and ten
seconds for 720p conversion in at least 19 of 20 trials per case. Report
starts from zero and resumes separately. Check a two-minute pause, a brief
connection loss and a long gap in subtitles. Verify upgrades and backup
restores in an Android emulator and Linux and Windows virtual machines.
See the [local results and remaining checks](docs/V2_VALIDATION.sv.md).

The [2.5.0 release](docs/releases/v2.5.0.md) includes the [series and download features for 2.1–2.3](docs/USER_GUIDE.md#series-and-downloads-in-development-builds) and [screen handoff and server casting for 2.4–2.5](docs/USER_GUIDE.md#continue-on-another-screen).
The [Android test](scripts/android-app-test.mjs) includes an airplane mode and reconnect scenario.

## Kinora 2.0

The first target is a complete viewing session across phone, desktop and TV.
Start a stream, change subtitles, interrupt the connection, resume on a
different source and continue to the next episode. Keep the 1.0 library
and settings intact. The milestones below are proposed checkpoints.
Development builds have no release date yet.

| Milestone | Implemented on the development branch | Acceptance work before release |
| --- | --- | --- |
| 1.1 • Casting | Bounded reconnection attempts on transport failure, format rejection fallback, subtitle changes and episode handoff to the same receiver | Test direct MP4, remux and conversion with a simulated receiver, Android MediaCodec in an emulator and desktop FFmpeg. Verify local playback stays silent during handoff. |
| 1.2 • Streams | Public page cache, shared concurrent add-on lookups, source ordering, opt-in local timings | Compare 20 cold and warm starts per transport and resume at 29 minutes. Record median, 95th percentile, time to first frame and failures separately. Verify no local torrent traffic for HTTPS or cloud playback. |
| 1.3 • Episodes | Per-series audio and subtitle languages, explicit Off, cancellable countdown | Test multilingual season packs, missing language tags and reordered tracks. Check that the episode checkpoint wins on resume. |
| 1.4 • Home | Configurable rows and horizontal resume cards | Verify focus, large text and touch on small screens. Add optional local suggestions and row reordering. |
| 1.5 • Devices | Separate local profiles, opt-in Streams history sync, conflict handling and revocable QR pairing. Two-client API tests cover separate accounts and replay. | Verify cross-device resume and restart with two clients and simulated clock drift. |
| 1.6 • TV | Remote focus for opening, cancelling and leaving a title, including the next episode countdown. Tests cover returning to the same poster. | Complete an Android TV emulator session using only remote key events, including search and subtitles. |
| 1.7 • Linux | Native Wayland playback, X11 fallback and Flatpak test modes for Weston and the Documents portal. | Run the portal check on GNOME and KDE in virtual machines and review source packaging for Flathub. |
| 1.8 • Offline | Android Wi-Fi queue, free-space checks on Unix and Windows, automated disconnect recovery and offline subtitle checks. | Verify disk exhaustion and recovery in a Windows VM. Test network switching and airplane mode in the Android emulator. |
| 1.9 • Release quality | Signed APK upgrade checker with optional emulator installs, stable update selection and populated 1.0 database rollback test. | Run upgrade installs on a clean emulator and test Linux package upgrades before tagging. |
| 2.0 • Stable | Pending validation | Publish after the playback, migration and release checks pass. Include checksums, installation instructions and known limitations. |

## Original implementation phases

Kinora is built in eight phases. Each phase ends with something usable, and each has acceptance criteria that are checked by tests or by running the real app. A box is ticked only when the feature has been verified.

Status key:

- ✅ done and verified
- 🟡 partly done
- ⬜ not started

| Phase | Status |
| --- | --- |
| 1. Foundation | ✅ |
| 2. Playback | ✅ (embedded video is experimental: Linux X11 and Wayland tested, Windows untested, macOS uses the player window) |
| 3. Local library | ✅ (remaining items listed below) |
| 4. Metadata and organisation | 🟡 (every item built; 100 % of 115 films and 98.6 % of 72 shows matched against local mocks, the real services not measured) |
| 5. Network sources | 🟡 (SMB, WebDAV and DLNA built; not yet tried against a Windows share) |
| 6. Media server | Software fallback tested, hardware checks optional |
| 7. Plugins | ✅ (metadata, subtitle and item action plugins; per-plugin settings, a catalogue and signing are not planned yet) |
| 8. Polish and release | 🟡 (started: Swedish, accessibility, large libraries with windowed grids, user guide in English and Swedish, tests on Windows and macOS in CI, a Windows installer, a Linux package and an Android app) |

## Phase 1: Foundation ✅

- [x] Cargo workspace with a Rust core split into crates (`kinora-core`, `-db`, `-media`, `-library`, `-playback`) and a thin Tauri app
- [x] Data folder discovery (`KINORA_DATA_DIR` override), logging to the console and rolling files
- [x] SQLite schema with migrations, WAL mode and foreign keys; the full schema for later phases ([DATABASE_SCHEMA.md](DATABASE_SCHEMA.md))
- [x] Typed settings with validation, stored per section
- [x] React + TypeScript + Tailwind shell with an original visual identity, dark and light themes, sidebar navigation, and pages for every area. Planned areas say which phase they belong to.
- [x] In-browser mock backend for UI development and tests
- [x] App icons; bundle configuration (deb with libmpv and ffmpeg dependencies)

## Phase 2: Playback ✅

- [x] Open local files (dialog, command line) and URLs (http/https/HLS)
- [x] Play/pause, stop, absolute and relative seek, frame step forward and back
- [x] Volume (up to 150 %), mute, speed 0.1–8×
- [x] Audio and subtitle track selection, external subtitle loading, subtitle and audio delay
- [x] Chapters, A–B loop, screenshots, aspect override, fullscreen, always on top
- [x] Hardware decoding modes, picture adjustments, audio device selection
- [x] Resume points with track and delay restore; resume and watched thresholds
- [x] Watch history; the media title is kept after the file ends
- [x] Keyboard shortcuts (table in Settings → Shortcuts)
- [x] Now Playing page and a mini player
- [x] Tests: libmpv integration tests with generated media (`crates/kinora-playback/tests`); real-app run under Xvfb
- 🟡 Video inside the main window: experimental on Windows (compiles, not run on hardware); render-API embedding is planned for phase 8 (see [TD-3](TECHNICAL_DECISIONS.md#td-3-video-surface))

## Phase 3: Local library ✅

- [x] Libraries of six kinds with several folders each
- [x] Incremental scanning, missing and restored files, unreachable folders handled without data loss, cancellation, progress UI
- [x] Symbolic links inside a library folder followed only inside it and once, with loops, dangling and outside links reported; at most 64 folders deep and 100 skipped paths listed ([TD-28](TECHNICAL_DECISIONS.md#td-28-scanning-symbolic-links); tests in `crates/kinora-library/tests/scan.rs`)
- [x] Probing (streams, HDR, chapters, tags; at most 128 streams and 64 tags per object from a hostile answer, [TD-25](TECHNICAL_DECISIONS.md#td-25-ffprobe-answers)) and identification of movies, episodes (including multi-episode files) and music
- [x] External subtitle sidecars by name and language, at most 32 per video from the first 1 000 subtitle files looked at ([TD-22](TECHNICAL_DECISIONS.md#td-22-subtitle-discovery); tests in `crates/kinora-media/src/subtitles.rs`)
- [x] Item hierarchy (show → season → episode, artist → album → track) with pruning of empty items
- [x] Thumbnails from video; generated title cards when there is no artwork
- [x] Folder watching with debounced rescans
- [x] Grids with sorting, filters and full-text search; detail pages for every kind; home rows (continue watching, next up, recently added, favourites). Search ignores case and accents, also for `ø`, `æ`, `ß` and `ł` ([TD-27](TECHNICAL_DECISIONS.md#td-27-search-folds-the-letters-the-tokenizer-keeps); tests in `crates/kinora-db/tests/search.rs`)
- [x] Watched and favourite state (recursive for shows and seasons); manual edits with field locking
- [x] Concurrent scans of several libraries (`BEGIN IMMEDIATE` write transactions; regression test)
- [x] Tests: DB unit and integration tests, scan tests on generated media, real-app WebDriver test (`e2e/library.mjs`)

Remaining items, scheduled into phase 4 because they depend on its queue and metadata work:

- [x] Queue playback: play an album, a season or a playlist in order. Implemented as Kinora's own queue (`kinora-playback::Queue`) that loads the next file when mpv reports end of file, so history and resume points stay per entry.
- [x] Choosing between versions when an item has several files: the highest resolution plays unless the user picks another version (`user_item_data.preferred_file_id`)
- [x] Local artwork next to media (`poster.jpg`, `folder.jpg`, `cover.jpg`, `fanart.jpg`, `<file>-poster.jpg`, `seasonNN-poster.jpg`, artist images)
- [x] NFO files (`movie.nfo`, `<file>.nfo`, `tvshow.nfo`, `album.nfo`, `artist.nfo`)
- [x] Manual "fix match": search a provider and pick the right result
- [x] Merging and splitting items, moving an episode to another show (scans place only unlinked files, so corrections hold)

## Phase 4: Metadata and organisation 🟡

Goal: libraries look complete without manual work, and stay correct when the user corrects them.

- [x] `kinora-metadata` crate: TMDB, TVmaze and MusicBrainz clients behind one `Matcher`, a per-provider rate limiter shared by every run, and a response cache in `metadata_cache` (empty results are not cached)
- [x] **TMDB** for movies and TV (user-supplied v3 key or v4 token; attribution with the TMDB logo in Settings → About); **TVmaze** for TV without a key; **MusicBrainz** (1 request/s, identifying User-Agent) and the **Cover Art Archive** for albums
- [x] Background matching after each scan, with progress and cancellation; a confidence threshold (title similarity and year); `match_status` (`unmatched`, `matched`, `manual`, `failed`); a manual match is never replaced by an automatic run; `locked_fields` are respected
- [x] "Fix match" search and "Refresh metadata" on item pages
- [x] Artwork download into `cache/artwork` (skipped when the image has not changed); local artwork next to the media wins
- [x] Artwork picker on the item page: posters, backgrounds and covers offered by TMDB (`/images`), TVmaze and the Cover Art Archive, or an image file; the choice (`source = 'user'`) survives refreshes and rescans; "Use automatic" restores the previous image. Only URLs a provider offered for that item are downloaded.
- [x] Credits from TMDB on item pages
- [x] People pages; genre browsing
- [x] Collections: hand-picked and smart (rules: kind, genre, years, unwatched, favourites, 4K, order, limit)
- [x] Provider collections: film series from TMDB's `belongs_to_collection` and from NFO movie sets, ordered by year, shown once two items are in the library; renaming is kept, deleting hides the series for good
- [x] Playlists: standard (library items, loose files and URLs) and smart; reordering; M3U/M3U8 import and export
- [x] The play queue: play next, add to queue, reorder, remove, shuffle, repeat, auto-advance
- [x] Global search across libraries (`/` or Ctrl+K); results in pages per kind with a total for each kind and "Show more" per group
- [x] Versions and NFO files (phase 3 remainders above)
- [x] Merging and splitting items (phase 3 remainder)
- **Tests so far:** `kinora-metadata` tests against a local HTTP mock of each provider (match, artwork, cache hits, offline and no-match, v3 key and v4 token, manual match kept on refresh); provider parser unit tests and matcher tests with hostile answers (10 000 cast members, crew entries, genres or results, wrong types and megabytes of text: within `MAX_CREDITS`, `MAX_GENRES`, `MAX_CANDIDATES` and `MAX_TEXT`, and a malformed or error answer leaves the item `unmatched` and retried, [TD-26](TECHNICAL_DECISIONS.md#td-26-provider-answers)); a 429 and a 5xx answer waited for and retried through the provider's shared limiter, and a service that never answers leaving its item unmatched while the run matches the other items through another provider, [TD-29](TECHNICAL_DECISIONS.md#td-29-a-provider-that-answers-slowly-or-with-errors); an opt-in test against the live APIs; the acceptance fixture (130 correctly named films with remakes, sequels, parts and punctuation, identified and matched against the local mock, and on request against the real TMDB: `tests/acceptance.rs`); DB tests for lists, queue order, search, people, versions and NFO precedence; NFO parser tests (including hostile input: a 50 MB file, deep nesting, repeated tags, entities, invalid UTF-8 and truncated XML, each within its caps); the real-app WebDriver test checks a live TVmaze match, fix match, the queue, collections, playlists with an M3U round trip, local artwork, search, people and genre pages, version choice and an NFO beside a movie.
- **Acceptance:** with a TMDB key, a folder of correctly named movies matches at least 95 % automatically in a test fixture. **Measured against the real TMDB service** on 2026-12-22: all 130 films in `crates/kinora-metadata/tests/acceptance.rs` got the right TMDB id (100 %), no wrong match, in about 35 s with images; the same films against the local mock run in CI. The first run (115 films) had one wrong match, `Dune.Part.Two.2024`, because the part was dropped from the title ([TD-40](TECHNICAL_DECISIONS.md#td-40-parts-in-film-titles)). These are well-known films with clean names; an unusual library may match less. TV shows, measured the same way against the local TVmaze mock: 71 of 72 (98.6 %), with remakes and country versions, no wrong match. With the network off, nothing errors and nothing blocks (covered by the offline test). Edited fields survive a full refresh (covered by `locked_fields_survive_metadata`).

## Phase 5: Network sources 🟡

- [x] Direct URL playback (http/https/HLS/DASH via mpv). Already available.
- [x] Saved network locations (`network_sources`), with credentials in the OS keychain
- [x] SMB2/3 browsing and playback (native client and a local streaming proxy, [TD-12](TECHNICAL_DECISIONS.md#td-12-network-sources)), with resume and history by `smb://` address
- [x] Libraries on SMB shares with periodic rescans (Settings → Libraries; NFO files, artwork and subtitles mirrored locally)
- [x] WebDAV locations: browsing, playback, resume and libraries, as for SMB (HTTP Basic authentication)
- [x] DLNA/UPnP browsing: servers found with SSDP on the Network page, folders browsed through ContentDirectory, files played in order under the server's titles (not as libraries)
- [x] Offline handling: network libraries show their last known state while unreachable (files marked missing, items and metadata kept, restored without re-probing)
- **Tests so far:** `kinora-network` against a local Samba 4 server (`scripts/samba-test-server.sh`: listing, ranged reads, wrong password, the proxy refusing a forged token) and the Linux Secret Service; the real-app test adds a location through the dialog, browses, plays, resumes by `smb://` address, checks that the password is in the keychain and nowhere in the data folder, adds a share folder to a new library (both movies found, the NFO plot and the local poster applied, files probed, an item played), removes the location and checks that a rescan keeps the items as missing. WebDAV: `kinora-network` against a local WsgiDAV server (`scripts/webdav-test-server.sh`: listing, ranged reads, wrong password, a folder that does not exist), canned `PROPFIND` answers (the 8 MiB body and 10 001 response caps, odd `href`s, invalid UTF-8, see [TD-23](TECHNICAL_DECISIONS.md#td-23-webdav-listings)), and the same real-app steps (wrong password, browse, play, resume by `http://` address, a library on it, password absent from the data folder). DLNA: `kinora-network` against a local minidlna server (`scripts/dlna-test-server.sh`: discovery, browsing to a film, a ranged read of its URL, an unknown folder), canned SSDP and DIDL-Lite answers (the 8 MiB body, 50 000-element, 10 000-entry, attribute, nesting and duration caps, odd answers and file URLs, see [TD-24](TECHNICAL_DECISIONS.md#td-24-dlna-answers)), and the real-app test finds the server on the Network page, opens its folders, plays a film (queued with its sibling, shown and recorded under the server's title) and resumes it. `kinora-library` scans a stand-in share through `RemoteFs` (mirror, deleted sidecars, offline, back online).
- **Acceptance:** tested against a Samba container and a Windows share in CI or a documented manual test (**Samba done, Windows share not yet**). Credentials never appear in the database or logs.

## Phase 6: Media server 🟡

- [x] `kinora-server` binary (axum) reusing the crates and the database; runs headless, accounts managed from the command line ([TD-14](TECHNICAL_DECISIONS.md#td-14-media-server-phase-6-first-part-built))
- [x] Accounts (Argon2id), sessions (tokens stored hashed), sign-in throttling that bursts cannot outrun, a cap on parallel Argon2 work, an admin role; per-user watch state (`Database::for_user`)
- [x] REST API for browsing (libraries, item queries, details, continue watching, next up), progress reporting, watched and favourite flags, and images; every route is documented in [docs/SERVER_API.md](docs/SERVER_API.md), and a test reads the router and the document's route table and fails when a route has no row there (or a row has no route)
- [x] Playback sessions: what each signed-in device is playing (from its progress reports, with direct play or transcoding), for administrators (`GET /api/playing`, "Playing now" on the server's page in the app)
- [x] Direct play with HTTP ranges, for local files and files on saved SMB/WebDAV locations (through the stream proxy); transcoding reads shares the same way
- [x] FFmpeg HLS sessions per account: copy when the source fits (H.264/AAC within the height), else libx264/AAC scaled down; idle sessions ended; limits per account and in total
- Optional hardware encoder checks (VAAPI, NVENC, QSV, VideoToolbox, and the Raspberry Pi 4's V4L2 encoder) where available: **built** (`--hw-encoder`, TD-21): each is tried once at start and libx264 takes over when it fails, at start or mid-run (tested); VideoToolbox makes real streams on GitHub's Macs in CI; VAAPI, NVENC, QSV and V4L2 remain unverified on physical devices
- [x] Runs on its own, e.g. on a Raspberry Pi (64-bit ARM): library commands (`add-library`, `remove-library`, `list-libraries`, `scan`, `match`) and scheduled scans with online lookup (`serve --scan-every N --match`) for local and mounted folders, an encoding height cap (`--max-transcode-height`), a hardened systemd service and a guide ([docs/RASPBERRY_PI.md](docs/RASPBERRY_PI.md)); built and tested for ARM64 under qemu and in CI. Not yet tried on a real Pi
- [x] Binds to localhost by default; LAN access only with `--allow-lan` after an admin password exists; never exposed publicly by default; header timeout, connection limits and a Host check against DNS rebinding
- [x] The desktop app as a client of a remote server: sign-in with the token in the keychain, browsing with cached posters, direct play through a local proxy that adds the token (the player never holds it), progress back to the server
- [x] Downloads page: offline copies of server items, resumable with HTTP ranges (a range or body that does not match the request fails the download, never finishes it), played without the server, progress reported back when it is reachable
- [x] Smaller downloads (1080p/720p/480p): the server transcodes, the app remuxes the HLS stream into MP4
- [x] Transcoded (HLS) playback from the desktop client: a streaming quality per server (1080p/720p/480p), started at the resume point and shown in film time
- **Tests so far:** `kinora-server` API and transcoding tests over HTTP (see TD-14), `kinora-db` tests for accounts, sessions and per-user state, the desktop client against a real server, canned loopback answers for the client's caps (a 500 000-value list, a 1 MiB string, deep nesting, invalid UTF-8, wrong types and a shortened error, see [TD-32](TECHNICAL_DECISIONS.md#td-32-answers-from-a-kinora-server)), and the real app signing in, browsing and playing from a server.
- **Acceptance:** API tests (**done for the parts built**); transcoding tests on generated media (**done**: encode, copy, a real HLS client); a security review of the auth flows before LAN mode is enabled (**done**: an independent review found 2 high, 2 medium and 4 low issues, all fixed and tested; remaining minor points are listed in TD-14).

## Phase 7: Plugins ✅

- [x] wasmtime host for WebAssembly components (WIT interfaces), with no ambient access: no WASI is linked; network only through a host call limited to granted hosts ([TD-13](TECHNICAL_DECISIONS.md#td-13-plugins-phase-7-first-part-built))
- [x] Manifest with declared permissions; an install dialog that shows them (nothing granted until ticked); permissions stored in `plugins.granted_permissions`; per-host network allow-lists
- [x] Extension points: metadata providers ("Fix match" and automatic matching of films and shows), subtitle providers ("Find subtitles…" in the player, loaded again on later plays), item actions ("Plugin actions" on a title's page; links open only after the user agrees)
- [x] Resource limits (fuel, memory, requests, response size) and crash isolation (a fresh instance per call; traps end only that call)
- [x] An example plugin (`plugins/tvmaze-example`) and plugin developer documentation ([docs/PLUGINS.md](docs/PLUGINS.md))
- **Tests:** the host against real test components (limits, sandbox, network grants, subtitles checked, actions tidied and links checked), the example plugin, stored grants, and the real-app E2E run (install, "Fix match", turn off, remove; a subtitle found, loaded and loaded again; item actions with a message and a link opened only after agreeing).

## Phase 8: Polish and release 🟡

- [ ] Embedded video on Linux and macOS through the mpv render API: **Linux under X11 done** another way (a child window mpv draws into, kept over the Now playing page's video area and hidden under menus and on other pages; checked in the real app under Xvfb, `e2e/embedded.mjs`). Wayland uses the libmpv software render API in a GTK overlay. Remaining work includes macOS and testing in a Windows VM.
- [ ] Accessibility pass (keyboard navigation everywhere, screen-reader labels, reduced motion): **started**, see TD-18: axe-core finds nothing on the main pages in either theme and every Tab stop has a visible focus and a name (both checked in the real-app E2E run); reduced motion follows the setting and the system; Orca reads the controls, landmarks and page changes (checked by `e2e/screen-reader/check.sh` under xvfb); NVDA, VoiceOver, a person using Orca on a desktop, and the primary buttons' contrast are still to do
- [x] Localisation (English and Swedish first): the whole interface in Swedish, chosen in Settings → Interface; kept complete by a test (TD-17)
- [ ] Performance with large libraries (50k+ items: virtualised grids, query plans): **started**: library grids load 200 items at a time as you scroll, with the real count (they used to stop silently at 2000 per library); a test with 50 000 films checks pages and counts (45 ms for the first page, 90 ms for the last, in a debug build); pages pick their ids first and a single library's grid reads every sort off an index, in both directions, without sorting (all libraries, the movies view's two kinds, the home rows and the last-played order still sort; checked with `EXPLAIN QUERY PLAN` over 5 100 items); smart lists count every match and say when they are capped; library, collection and server grids are windowed (only the rows near the view are in the page, checked in the real app with 556 and 1056 films); a deep page of a library grid continues after the last item (`after_id`) instead of `OFFSET`, with one index read (checked by a test with 50 000 films: every film once for all six sorts, the last page as fast as the first, TD-19; the app's grid uses it, but the real-app E2E run was not run here)
- [x] Backup restore from the UI (checked, then applied at the next start with the previous library kept in `backups/`); export of watch history (CSV or JSON)
- [ ] Signed installers for Windows, macOS and Linux; auto-update (Tauri updater) with signature checks: **started**, a Linux `.deb` (Ubuntu 24.04) is built by CI on every push (artifact `kinora-linux-amd64-deb`), installed with apt and started there; locally the installed package passes the full real-app E2E run. A Windows installer (`kinora-windows-x64-setup`, libmpv and ffmpeg inside) is built the same way; a second machine installs it, scans and plays films with the installed app and uninstalls it ([TD-41](TECHNICAL_DECISIONS.md#td-41-windows-installer)). Not signed, no macOS installer, no auto-update yet
- [x] Android app for phones, tablets and TVs ([TD-42](TECHNICAL_DECISIONS.md#td-42-android)): the whole application, with files on the device, background music, a phone interface and a remote control; CI installs it in emulators and uses it. Still open: picture in picture, AV1 thumbnails
- [ ] CI that builds and tests on all three platforms: **mostly done**: Linux runs everything; Windows and macOS compile the whole workspace and run the tests of every crate except playback; the playback tests and the installed application run on Windows too; the media server is built and tested on 64-bit ARM. Still open: libmpv and the application on macOS
- [ ] User documentation: **started**, [docs/USER_GUIDE.md](docs/USER_GUIDE.md) covers everyday use and installing from source, with screenshots of the sample library (`scripts/doc-screenshots.cjs`); installers and per-platform guides come with the installers

## Cross-cutting rules

- **No feature is listed as working until it has been tested.** Unfinished screens say which phase they belong to.
- Respect provider terms, attribution and rate limits.
- No telemetry. No account or subscription is required for any local feature.
