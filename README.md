# Kinora

Kinora is a local-first media center for the desktop. You can play almost any file or stream the moment you open it, and turn your folders into a browsable movie, TV and music library. It needs no account, no subscription and no cloud service.

- **Playback** uses [libmpv](https://mpv.io), so Kinora decodes everything mpv can, with hardware acceleration.
- **The library** is stored in a single SQLite file on your machine. It works offline, and you can back it up with one click.
- **The app** is built with [Tauri 2](https://v2.tauri.app): a Rust core with a React interface. A media server, metadata providers and sandboxed plugins are planned (see [ROADMAP.md](ROADMAP.md)).

> **Status: early development (roadmap phases 1–3 of 8).** The playback and local-library features below are implemented and tested. Everything else is planned, and screens for planned features say so. Nothing here claims to work unless a test or a manual run in the real app showed it working.

## What works today

| Area | Implemented | How it was verified |
| --- | --- | --- |
| Open files and URLs | File dialog, a file passed on the command line, http(s)/HLS URLs | Real app under Xvfb; libmpv integration tests |
| Transport | Play/pause, stop, seek (absolute and relative), frame step, speed 0.1–8×, volume up to 150 %, mute | `kinora-playback` tests against real libmpv |
| Tracks | Audio and subtitle selection, loading external subtitles, subtitle and audio delay, preferred audio languages | libmpv tests |
| Navigation | Chapters, A–B loop, screenshots, aspect-ratio override, fullscreen, always on top | libmpv tests (fullscreen and on-top are set through mpv properties) |
| Picture | Hardware decoding mode (`no` / `auto-safe` / `auto`), brightness, contrast, saturation, gamma, hue | libmpv tests |
| Audio output | Device list and selection | libmpv tests |
| Resume | Resume points saved every 10 s and on stop; tracks and delays restored; watched threshold | DB tests and the real app |
| History | Watch history with completion state | Real app |
| Libraries | Movies, TV, anime, music, home videos, other; several folders per library | DB tests |
| Scanning | Incremental scans (path, size and modification time), probing with ffprobe, missing-file tracking, cancellation, progress, folder watching | `kinora-library` tests on generated media; real app through WebDriver |
| Identification | Movie title and year, show / season / episode (including multi-episode files), music from tags or the folder layout | `kinora-media` tests |
| Browsing | Grids, sorting, filters (unwatched, favourites, 4K), full-text search, show → season → episode and artist → album → track pages | Browser checks with the mock backend; real app through WebDriver |
| Item state | Watched/unwatched (also for whole shows and seasons), favourites, manual metadata edits that lock the edited fields | DB tests |
| Artwork | Thumbnails extracted from video; a generated title card when there is no image | Real app (thumbnails load over `asset://`) |
| Data | Database backup and verification, settings stored per section | DB tests |

### Known limitations

- **The video shows in a separate mpv window** on every platform, which is the default. Embedding video inside the Kinora window is experimental, Windows-only, and has not been tested on real hardware. The plan is in [TECHNICAL_DECISIONS.md](TECHNICAL_DECISIONS.md#td-3-video-surface).
- **No online metadata yet.** Items are named from their file names and tags. TMDB, TVmaze and MusicBrainz arrive in phase 4.
- **No queue or playlist playback yet.** Playing a track plays that track only. Album and playlist queues are part of phase 4.
- **Only built and tested on Linux so far.** The Windows build has been cross-compiled, not run. macOS has not been built.

## Installing dependencies

Kinora needs **libmpv** at run time and **ffmpeg/ffprobe** for library scans.

| Platform | Packages |
| --- | --- |
| Debian / Ubuntu | `sudo apt install libmpv-dev ffmpeg libwebkit2gtk-4.1-dev build-essential libssl-dev libayatana-appindicator3-dev librsvg2-dev` |
| Fedora | `sudo dnf install mpv-libs-devel ffmpeg webkit2gtk4.1-devel` (ffmpeg comes from RPM Fusion) |
| Arch | `sudo pacman -S mpv ffmpeg webkit2gtk-4.1` |
| macOS | `brew install mpv ffmpeg` (not yet tested) |
| Windows | Put `libmpv-2.dll` (and `mpv.lib` for linking) from an mpv dev build next to the executable or on `PATH`, and put `ffmpeg.exe` / `ffprobe.exe` on `PATH` or in `KINORA_FFMPEG_DIR` (not yet tested) |

Tooling: Rust **1.94** or newer and Node.js **20** or newer.

## Running from source

```bash
git clone https://github.com/felixarvid2/kinora && cd kinora
npm install
npm run tauri dev        # starts Vite and the app with hot reload
```

Other useful commands:

```bash
npm run dev              # UI only, in a browser, backed by an in-memory mock
npm test                 # frontend unit tests (Vitest)
npm run typecheck
cargo test --workspace   # Rust tests (the libmpv tests need libmpv and ffmpeg)
npm run tauri build      # release bundles (deb, AppImage, msi, dmg depending on platform)
```

Open a file directly with `kinora /path/to/file.mkv`.

### Environment variables

| Variable | Purpose |
| --- | --- |
| `KINORA_DATA_DIR` | Use this folder for the database, caches and logs instead of the OS default |
| `KINORA_FFMPEG_DIR` | Folder that contains `ffmpeg` and `ffprobe` |
| `RUST_LOG` | Log filter, e.g. `info,kinora=debug` |

### Where data lives

The data folder comes from the OS conventions (`~/.local/share/kinora` on Linux, `~/Library/Application Support/app.Kinora.Kinora` on macOS, `%APPDATA%\Kinora\Kinora\data` on Windows). It holds:

- `library.db`: the SQLite database (libraries, items, watch state, settings)
- `cache/`: thumbnails and artwork. It can be deleted; it is regenerated.
- `logs/`: daily rolling log files
- `screenshots/`, `backups/`, `plugins/`

Your media files are never modified.

## Documentation

- [ARCHITECTURE.md](ARCHITECTURE.md): subsystems, crates, data flow and threading
- [TECHNICAL_DECISIONS.md](TECHNICAL_DECISIONS.md): the research behind each choice, with the alternatives considered
- [DATABASE_SCHEMA.md](DATABASE_SCHEMA.md): every table and why it exists
- [ROADMAP.md](ROADMAP.md): phases, what is done and what comes next
- [CONTRIBUTING.md](CONTRIBUTING.md): setting up, code style, testing rules
- [e2e/README.md](e2e/README.md): the real-app end-to-end test

## Licence

Kinora is licensed under **GPL-3.0-or-later**. Distribution builds of libmpv and FFmpeg are usually GPL, so the combined application has to be GPL as well. See [TECHNICAL_DECISIONS.md](TECHNICAL_DECISIONS.md#td-8-licensing) for the details and for the LGPL route.

Metadata and artwork providers (planned) have their own terms. For example, TMDB requires the notice *"This product uses the TMDB API but is not endorsed or certified by TMDB."*, which is shown under Settings → About.
