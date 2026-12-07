# Kinora

Kinora is a local-first media center for the desktop. You can play almost any file or stream the moment you open it, and turn your folders into a browsable movie, TV and music library. It needs no account, no subscription and no cloud service.

- **Playback** uses [libmpv](https://mpv.io), so Kinora decodes everything mpv can, with hardware acceleration.
- **The library** is stored in a single SQLite file on your machine. It works offline, and you can back it up with one click.
- **Metadata** comes from TMDB (with your own API key), TVmaze and MusicBrainz, and artwork you keep next to your files is used first.
- **The app** is built with [Tauri 2](https://v2.tauri.app): a Rust core with a React interface. A first version of the media server (`kinora-server`) and of sandboxed WebAssembly plugins exists (see [ROADMAP.md](ROADMAP.md)).

> **Status: early development (roadmap phases 1–3 done; phases 4–8 under way).** The features below are implemented and tested. Everything else is planned, and screens for planned features say so. Nothing here claims to work unless a test or a run of the real app showed it working.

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
| Scanning | Incremental scans (path, size and modification time), probing with ffprobe, external subtitle sidecars beside a file (at most 32, from the first 1 000 looked at), missing-file tracking, cancellation, progress, folder watching | `kinora-library` tests on generated media; `kinora-media` tests for the sidecar names and limits; real app through WebDriver |
| Identification | Movie title and year, show / season / episode (including multi-episode files), music from tags or the folder layout | `kinora-media` tests |
| Browsing | Grids, sorting, filters (unwatched, favourites, 4K), full-text search, show → season → episode and artist → album → track pages; large libraries load 200 items at a time with the full count, and capped lists (smart lists, search) say how many match | Browser checks with the mock backend; real app through WebDriver (550 extra films paged, 1056 films in smart lists and search); DB test with 50 000 films |
| Item state | Watched/unwatched (also for whole shows and seasons), favourites, manual metadata edits that lock the edited fields | DB tests |
| Artwork | `poster.jpg`, `folder.jpg`, `cover.jpg`, `fanart.jpg`, `<file>-poster.jpg`, `seasonNN-poster.jpg` and artist images next to the media (preferred over downloads); downloaded posters and backdrops; thumbnails extracted from video; a generated title card when there is no image; an artwork picker (images offered by TMDB, TVmaze and the Cover Art Archive, or an image file) whose choice refreshes and rescans keep, with a reset to the automatic image | `kinora-library` and `kinora-metadata` tests; real app (a local `poster.jpg` is shown; TVmaze images in the picker, an image file, reset) |
| Online metadata | Matching after each scan (titles, years, overviews, genres, ratings, episode titles, credits from TMDB, artwork) with a confidence threshold; "Fix match" search; "Refresh metadata"; fields you edited are never overwritten; responses cached in SQLite; per-provider rate limits | `kinora-metadata` tests against a local mock of each API; TVmaze verified live in the real app; an opt-in live test (`cargo test -- --ignored`) |
| Queue | Playing an episode queues the rest of the show, a track the rest of the album; play next, add to queue, reorder, remove, shuffle, repeat one/all; auto-advance when a file ends | `kinora-playback` unit tests; real app (auto-advance after end of file) |
| Collections | Hand-picked collections, smart collections defined by rules (kind, genre, years, unwatched, favourites, 4K), and film series from TMDB (`belongs_to_collection`) or NFO movie sets, ordered by year; a hidden series stays hidden | DB tests, parser tests; real app (created through the UI; a series from two NFO files) |
| Playlists | Standard playlists mixing library items with loose files and URLs, smart playlists, reordering, M3U/M3U8 import (library paths map back to items) and export | DB tests, M3U unit tests; real app (export → import round trip, playing a playlist fills the queue) |
| NFO files | Kodi `movie.nfo`, `<file>.nfo`, `tvshow.nfo`, `album.nfo` and `artist.nfo` (XML or a bare provider URL): title, plot, tagline, genres, rating, directors, writers and cast become locked fields that providers do not overwrite; TMDB/IMDb/TVDB ids let matching skip the search. Only the first 4 MB is read, with fixed caps on elements, nesting and list lengths, so a hostile file cannot slow a scan. Re-read only when the file changes | parser unit tests, DB test, matcher test against the API mocks (and the live TVmaze lookup in the opt-in test); real app (a fixture `.nfo` beside a movie) |
| People and genres | Person pages with every credit; genre chips and a genre filter on library pages | DB test; real app (TVmaze cast) |
| Versions | An item with several files lists each version; choose one to play by default, or play a single version once | DB test; real app (360p chosen over 720p, Play uses it) |
| Organising | Merge duplicates (movies, shows with their seasons and episodes, albums, artists) keeping files, watch state, list entries and the old name as an alias; split a wrongly grouped version into its own item; move an episode to another show, season or number. Corrections hold across rescans | DB tests; real app (split, rescan, merge back through the UI; move an episode) |
| Network shares | Saved SMB 2/3 and WebDAV (`http(s)://`, HTTP Basic authentication) locations (NAS, Windows or Samba shares, Nextcloud and other web folders) browsed and played without mounting them; "Test connection" before saving; passwords in the system keychain, never in the database; playback through a token-protected stream proxy on 127.0.0.1 with seeking, resume and history under the file's `smb://` or `https://` address; play a whole folder in order. **Libraries on shares**: "Add to library" from a folder listing; files are probed and thumbnailed through the proxy, NFO files, artwork and subtitles beside them are copied to a local mirror; rescans on a schedule (default hourly); while a share is offline its items stay, marked missing. **DLNA/UPnP media servers** on the local network are found automatically (SSDP) and browsed; their files play in order under the server's titles, with resume and history |  `kinora-network` tests against a local Samba server, a local WsgiDAV server and the Linux Secret Service (gnome-keyring); a `kinora-library` test with a stand-in share (scan, mirror, offline, back online); real app (add through the dialog, browse, play, resume, a library on the share with its NFO and poster, offline, remove; the password is checked to be absent from the data folder), and the same for WebDAV (wrong password, browse, play, resume, a library on it); DLNA against a local minidlna server (discovery, browsing, playback with the server's title, resume) in `kinora-network` and in the real app |
| Plugins (early) | Sandboxed WebAssembly components installed from a folder on the Plugins page; the install dialog shows the manifest and the network hosts the plugin asks for, and nothing is allowed until you tick it; plugins get no file access at all, and their requests reach only the hosts you allowed; each call runs with time, memory and request limits. **Metadata plugins** add their results to "Fix match" and are asked by automatic matching when the built-in providers find nothing. **Subtitle plugins** are asked from "Find subtitles…" in the player; the file they return is checked (size, format, encoding) before it is loaded, and loaded again whenever that file plays. **Item action plugins** add actions to a title's page; they can show a message or suggest a web page, which opens only after you have seen the address and agreed. An example plugin (`plugins/tvmaze-example`) and a developer guide ([docs/PLUGINS.md](docs/PLUGINS.md)) | Host tests against a real test component (endless loop, memory, panic, no files, network only to granted hosts, no redirects, size caps); the example plugin against the real TVmaze (opt-in); real app (install, "Fix match" result applied, turn off, remove; a subtitle found, loaded and shown as a track, loaded again on the next play, bad files refused; item actions listed, a message shown, a link opened only after "Open link" and only once, bad links refused); the install dialog in the browser build |
| Interface language | English and Swedish, chosen in Settings → Interface; the whole interface, dates and numbers follow it (backend messages and media data stay as they are) | A test fails on any untranslated string; real-app E2E switches to Swedish and back |
| Search | One search box (`/` or Ctrl+K) across every library, grouped by kind, title matches first | DB test; real app |
| Data | Database backup and verification; restore from a backup (checked first, applied at the next start, the previous library kept in the backups folder); watch history export as CSV or JSON; settings stored per section | DB tests (staging, applying at start, cancel, a damaged staged file set aside); real app (export of both formats, a backup staged and cancelled from Settings, and a start with a staged backup that replaced the library and kept the old one) |
| Media server (early) | `kinora-server`: accounts with Argon2id passwords, sign-in sessions, a REST API for libraries, items, progress, watched and favourite flags, images, direct play with ranges and HLS transcoding (copy or H.264/AAC, per-account sessions), what each device is playing (for administrators), also for files on saved SMB and WebDAV locations; localhost by default, LAN only with `--allow-lan` after an admin password exists. **The desktop app as its client**: sign in to a server from the Network page (the token goes to the system keychain, the password is not kept), browse its libraries, shows and seasons with cached posters, play from it (direct play, or streamed at 1080p/720p/480p while the server transcodes, through a local proxy that adds the token, so the player never holds it), and the position goes back to the server so any device continues there. **Downloads**: keep an offline copy of a film, episode or track from a server, as the original file or a smaller 1080p/720p/480p MP4 the server converts (pause, resume where it stopped, remove); copies play without the server and report where you stopped when it can be reached. **On its own (a Raspberry Pi)**: the server can add and scan its own libraries (`add-library`, `scan`, `serve --scan-every`) and look up their metadata online (`match`, `--match`), caps what it encodes (`--max-transcode-height`), and ships with a systemd service; see [docs/RASPBERRY_PI.md](docs/RASPBERRY_PI.md) | API tests over HTTP; transcoding tests with generated media and FFmpeg's HLS client; streaming and transcoding files from the local Samba and WsgiDAV servers; DB tests for accounts and per-user state; the app's client tested against a real server (sign-in, posters, resume points, header only for that server, progress, signing in again, removal); mpv test that the header is sent for one file only; real app (sign in through the dialog, browse, play, progress on the server, no stream without a token, a download through the UI played offline from the server's position, removal); download tests against a real server (whole file, resume with a range, pause, offline progress); the server's library commands through the real binary (wrong input refused, a scan, share libraries left alone, a scan at start); the encoding cap through HLS; built for 64-bit ARM and its tests run under qemu; the service's command run as its own user on the LAN. Not yet on a real Raspberry Pi |

### Known limitations

- **The video shows in a separate mpv window** by default. Embedding it inside the Kinora window (Settings → Video display → Embedded) is experimental: on Linux under X11 the video shows on the Now playing page (tested in the real app under Xvfb); on Windows it compiles but has not been run on real hardware; on Wayland and macOS the player window is used. See [TECHNICAL_DECISIONS.md](TECHNICAL_DECISIONS.md#td-3-video-surface).
- **Movies need a TMDB API key** (free, entered under Settings → Metadata). Without one, movies keep the names from their files unless a metadata plugin matches them; TV uses TVmaze and music uses MusicBrainz, which need no key. TMDB matching has been tested against a mock of its API, not yet with a real key in the app.
- **Phase 4 is functionally complete**, except that TMDB matching has not yet been measured against the 95 % goal with a real key. See [ROADMAP.md](ROADMAP.md).
- **Network shares** have been tested against Samba 4 and WsgiDAV on Linux only, not yet against a Windows or NAS share or a Nextcloud server. WebDAV supports HTTP Basic authentication only (no Digest), and should be used over `https://` except on a trusted home network. DLNA has been tested against minidlna only, and DLNA servers can be browsed and played but not added to a library (their folders are the server's own views, without file names or sidecar files). The macOS Keychain and the Windows Credential Manager are used through the same `keyring` crate but have not been tested. The periodic rescan of network libraries is covered by a unit test of its timing, not by an end-to-end run.
- **The application is built and tested on Linux only.** On Windows and macOS, CI compiles the whole workspace and runs the tests of every crate except playback, but the application has not been run there. The media server is also built for 64-bit ARM (Raspberry Pi) and its tests run there under emulation; it has not been run on a real Pi.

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
git clone https://github.com/felixarvid2/Kinora kinora && cd kinora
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

### Media server (early)

`kinora-server` serves the same library over a REST API: accounts, browsing, progress per account, images, direct play and HLS transcoding (ffmpeg must be installed, as for the app). The desktop app on another computer is its client: **Network → Kinora servers → Add server**, with the server's address and an account made with `add-user`. Any HTTP client works too.

```bash
cargo run -p kinora-server -- add-user Ada --admin    # asks for a password (8+ characters)
cargo run -p kinora-server                             # http://127.0.0.1:8686, this computer only
curl -s -H 'Content-Type: application/json' -d '{"name":"Ada","password":"…"}' http://127.0.0.1:8686/api/auth/login
```

It shares the desktop app's data folder (or `--data-dir`), and reads passwords for network locations from the same keychain, so run it as the same user. It listens only on `127.0.0.1` unless you pass `--allow-lan` with `--bind 0.0.0.0:8686`, which it refuses until an administrator with a password exists. Clients must address it by IP address, `localhost`, a single-label name (`nas`) or a `.local`/`.home.arpa`/`.lan`/`.internal` name; add `--allow-host NAME` for any other name. It does not speak HTTPS: keep it on your home network and never forward its port to the internet. Details: [TD-14](TECHNICAL_DECISIONS.md#td-14-media-server-phase-6-first-part-built).

### Environment variables

| Variable | Purpose |
| --- | --- |
| `KINORA_DATA_DIR` | Use this folder for the database, caches and logs instead of the OS default |
| `KINORA_FFMPEG_DIR` | Folder that contains `ffmpeg` and `ffprobe` |
| `RUST_LOG` | Log filter, e.g. `info,kinora=debug` |

### Where data lives

The data folder comes from the OS conventions (`~/.local/share/kinora` on Linux, `~/Library/Application Support/app.Kinora.Kinora` on macOS, `%APPDATA%\Kinora\Kinora\data` on Windows). It holds:

- `library.db`: the SQLite database (libraries, items, watch state, settings)
- `cache/`: thumbnails, downloaded artwork and copies of local artwork. It can be deleted; it is regenerated on the next scan and metadata refresh.
- `logs/`: daily rolling log files
- `screenshots/`, `backups/`, `plugins/`

Your media files are never modified.

## Documentation

- [docs/USER_GUIDE.md](docs/USER_GUIDE.md): using Kinora (libraries, playback, network shares, the server, plugins, backups)
- [ARCHITECTURE.md](ARCHITECTURE.md): subsystems, crates, data flow and threading
- [TECHNICAL_DECISIONS.md](TECHNICAL_DECISIONS.md): the research behind each choice, with the alternatives considered
- [DATABASE_SCHEMA.md](DATABASE_SCHEMA.md): every table and why it exists
- [ROADMAP.md](ROADMAP.md): phases, what is done and what comes next
- [CONTRIBUTING.md](CONTRIBUTING.md): setting up, code style, testing rules
- [docs/PLUGINS.md](docs/PLUGINS.md): writing a plugin
- [e2e/README.md](e2e/README.md): the real-app end-to-end test

## Licence

Kinora is licensed under **GPL-3.0-or-later**. Distribution builds of libmpv and FFmpeg are usually GPL, so the combined application has to be GPL as well. See [TECHNICAL_DECISIONS.md](TECHNICAL_DECISIONS.md#td-8-licensing) for the details and for the LGPL route.

Metadata and artwork providers have their own terms. TMDB requires the notice *"This product uses the TMDB API but is not endorsed or certified by TMDB."*; it is shown under Settings → About together with credits for TVmaze (CC BY-SA), MusicBrainz (CC0) and the Cover Art Archive. Kinora keeps to each provider's rate limits and identifies itself with a User-Agent.
