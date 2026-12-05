# Roadmap

Kinora is built in eight phases. Each phase ends with something usable, and each has acceptance criteria that are checked by tests or by running the real app. A box is ticked only when the feature has been verified.

Status key:

- ✅ done and verified
- 🟡 partly done
- ⬜ not started

| Phase | Status |
| --- | --- |
| 1. Foundation | ✅ |
| 2. Playback | ✅ (embedded video surface is experimental) |
| 3. Local library | ✅ (remaining items listed below) |
| 4. Metadata and organisation | ⬜ |
| 5. Network sources | ⬜ (direct URL playback already works) |
| 6. Media server | ⬜ |
| 7. Plugins | ⬜ |
| 8. Polish and release | ⬜ |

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
- [x] Probing (streams, HDR, chapters, tags) and identification of movies, episodes (including multi-episode files) and music
- [x] Item hierarchy (show → season → episode, artist → album → track) with pruning of empty items
- [x] Thumbnails from video; generated title cards when there is no artwork
- [x] Folder watching with debounced rescans
- [x] Grids with sorting, filters and full-text search; detail pages for every kind; home rows (continue watching, next up, recently added, favourites)
- [x] Watched and favourite state (recursive for shows and seasons); manual edits with field locking
- [x] Concurrent scans of several libraries (`BEGIN IMMEDIATE` write transactions; regression test)
- [x] Tests: DB unit and integration tests, scan tests on generated media, real-app WebDriver test (`e2e/library.mjs`)

Remaining items, scheduled into phase 4 because they depend on its queue and metadata work:

- [ ] Queue playback: play an album, a season or a playlist in order (mpv playlist with per-entry history)
- [ ] Choosing between versions when an item has several files (playback currently picks the highest resolution)
- [ ] Local artwork and NFO files next to media (`poster.jpg`, `folder.jpg`, `movie.nfo`)
- [ ] Manual "fix match" (merge or split items, move an episode to another show)

## Phase 4: Metadata and organisation ⬜

Goal: libraries look complete without manual work, and stay correct when the user corrects them.

- [ ] `kinora-metadata` crate with a `MetadataProvider` trait (`search`, `details`), a per-provider rate limiter, and a response cache in `metadata_cache`
- [ ] **TMDB** for movies and TV (user-supplied API key; attribution shown); **TVmaze** as the TV fallback (no key, 20 calls per 10 s); **MusicBrainz** (1 request/s, proper User-Agent) and the **Cover Art Archive** for music
- [ ] Background matching after scans; match confidence; `match_status`; respect `locked_fields`
- [ ] Artwork download into `cache/artwork`, with the artwork picker on the item page
- [ ] Credits and people pages; genre browsing
- [ ] Collections (manual, smart filters, provider collections) and playlists (standard and smart)
- [ ] The queue and the other phase 3 remainders above
- [ ] Global search across libraries
- **Acceptance:** with a TMDB key, a folder of correctly named movies matches at least 95 % automatically in a test fixture. With the network off, nothing errors and nothing blocks. Edited fields survive a full refresh (automated test).

## Phase 5: Network sources ⬜

- [x] Direct URL playback (http/https/HLS/DASH via mpv). Already available.
- [ ] Saved network locations (`network_sources`), with credentials in the OS keychain
- [ ] SMB2/3 browsing and playback (decision between OS mounts and a native client, [TD-12](TECHNICAL_DECISIONS.md#td-12-network-sources-planned-phase-5)), libraries on SMB shares with periodic rescans
- [ ] WebDAV and DLNA/UPnP browsing
- [ ] Offline handling: network libraries show their last known state while unreachable
- **Acceptance:** tested against a Samba container and a Windows share in CI or a documented manual test. Credentials never appear in the database or logs.

## Phase 6: Media server ⬜

- [ ] `kinora-server` binary (axum) reusing the crates and the database; can run headless
- [ ] Accounts (Argon2id), sessions, an admin role; per-user watch state
- [ ] REST API for browsing, playback sessions, progress reporting, and images
- [ ] Direct play and direct stream; FFmpeg HLS transcoding when needed, with hardware encoders where available
- [ ] Binds to localhost by default; LAN access only after an admin password exists; never exposed publicly by default
- [ ] The desktop app as a client of a remote server; a Downloads page for offline copies
- **Acceptance:** API tests; transcoding tests on generated media; a security review of the auth flows before LAN mode is enabled.

## Phase 7: Plugins ⬜

- [ ] wasmtime host for WebAssembly components (WIT interfaces), with no ambient access
- [ ] Manifest with declared permissions; an install dialog that shows them; permissions stored in `plugins.granted_permissions`; per-host network allow-lists
- [ ] Extension points: metadata providers, subtitle providers, item actions
- [ ] Resource limits (fuel or epochs, memory) and crash isolation
- [ ] An example plugin and plugin developer documentation
- **Acceptance:** a plugin without the `network` permission cannot make a request (test). A misbehaving plugin cannot block or crash the app.

## Phase 8: Polish and release ⬜

- [ ] Embedded video on Linux and macOS through the mpv render API; tested on Windows hardware
- [ ] Accessibility pass (keyboard navigation everywhere, screen-reader labels, reduced motion)
- [ ] Localisation (English and Swedish first)
- [ ] Performance with large libraries (50k+ items: virtualised grids, query plans)
- [ ] Backup restore from the UI (verification already exists); export of watch history
- [ ] Signed installers for Windows, macOS and Linux; auto-update (Tauri updater) with signature checks
- [ ] CI that builds and tests on all three platforms
- [ ] User documentation

## Cross-cutting rules

- **No feature is listed as working until it has been tested.** Unfinished screens say which phase they belong to.
- Respect provider terms, attribution and rate limits.
- No telemetry. No account or subscription is required for any local feature.
