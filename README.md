<div align="center">

# Kinora

**A local-first media center for your computer, your Android phone and your TV.**
Play almost any file, turn your folders into a movie, TV and music library, and stream it to your
other devices. Local playback needs no account or subscription.

![Kinora's home page: continue watching, next up and recently added films](docs/images/home.webp)

[User guide](docs/USER_GUIDE.md) ([svenska](docs/USER_GUIDE.sv.md)) · [Roadmap](ROADMAP.md) ([svenska](ROADMAP.sv.md)) · [Architecture](ARCHITECTURE.md) ·
[Plugins](docs/PLUGINS.md) · [Linux server](docs/LINUX_SERVER.md) · [Raspberry Pi server](docs/RASPBERRY_PI.md)

</div>

> [!NOTE]
> **Early development.** Kinora is developed and most thoroughly tested on Linux. The Windows
> installer is installed and used by a test in CI, but has not been tried on ordinary computers yet.
> The Android app is new: it is tested in emulated phones, a tablet and TVs, not yet on real ones.
> On macOS only the tests run, not the app. Nothing below is listed as
> working unless a test or a run of the real app showed it working:
> [docs/FEATURES.md](docs/FEATURES.md) lists every feature and how it was checked.

## Features

| | |
| --- | --- |
| ▶️ **Plays everything** | Built on [libmpv](https://mpv.io): hardware decoding, subtitles and audio tracks, chapters, A–B loop, speed, resume where you stopped. |
| 📚 **Your library** | Movies, TV, anime, music and home videos from your own folders, with posters, search, filters, collections and playlists. Kept in one SQLite file on your computer. |
| 🏷️ **Metadata** | Titles, artwork, cast and episode names from TMDB (your own free key), TVmaze and MusicBrainz. Your `.nfo` files, local artwork and your own edits always win. |
| 🌐 **Network shares** | Browse and play SMB, WebDAV and DLNA without mounting anything, or make a share a library. Passwords stay in the system keychain. |
| 📺 **Chromecast** | Cast video and text subtitles on the local network. Automatic mode can convert video for the receiver. See [compatibility and setup](docs/USER_GUIDE.md#cast-to-chromecast-experimental). |
| 🖥️ **Media server** | [Kinora Server](docs/LINUX_SERVER.md) shares your library with signed-in viewers. It supports transcoding, offline downloads, account management and scheduled backups. Run it on Linux, a Raspberry Pi or with Docker Compose. |
| 🎬 **Watch together** | [Open the server in a browser](docs/USER_GUIDE.md#watch-in-a-browser-and-invite-others) and choose **Library**. Start a film and invite other viewers on the same server. The host can pause or seek for everyone. Each viewer chooses their own audio and subtitles. |
| 🏠 **Profiles** | Organize your home screen, follow shows, hide spoilers and set a PIN for your profile. Suggestions use local history. You can also [compare your history with Trakt or AniList](docs/USER_GUIDE.md#compare-watch-history-with-trakt-or-anilist-v39). |
| 🧩 **Plugins** | Sandboxed WebAssembly plugins for metadata, subtitles and item actions, which get no file access, and network access only to the hosts you allow. Stream plugins are scripts that run inside Kinora, outside the sandbox: install only ones you trust. |
| 🍿 **Streams** | Browse public-domain and openly licensed films and TV series from the Internet Archive with the [Open Streams plugin](https://github.com/felixarvid2/kinora-plugins/tree/main/plugins/open-streams): popular and newest catalogs, episode lists, quality choices from 4K to 480p, torrent and HTTPS sources, subtitles, custom pages, and streaming over BitTorrent or HTTPS. It comes with Kinora: press **Install** on the Streams page and it runs inside the app, on Android too; the Stremio-compatible HTTP add-on still works for other clients. |
| ▶️ **One-tap playback** | Choose **Play now** or **Resume** on a title in Streams. [Set source preferences](docs/USER_GUIDE.md#one-tap-playback-in-streams) for your profile in **Settings → Playback**, or pick a file with **Choose source**. Manage Real-Debrid and Stremio add-ons under **Settings → Streams**. |
| ⏭️ **Next episode** | When a streamed episode finishes, Kinora looks for the same source type, the nearest resolution and similar codecs for the next episode. Turn this off in **Settings → Playback** or cancel while the next episode loads. |
| ☁️ **Real-Debrid** | In the native app, go to **Settings → Streams → Real-Debrid → Get my API token**. Paste your personal token into Kinora to browse videos in your account. The device keychain stores the token until you disconnect. Manually choosing **Play via Real-Debrid** can add a magnet to your account, including the next episode when autoplay is on. Automatic source selection only checks existing transfers. Neither path falls back to local BitTorrent. |
| 🧩 **Stremio add-ons** | Go to **Settings → Streams → Stremio add-ons** to install or remove a provider. You can enable Torrentio after connecting Real-Debrid and reviewing the information shared with the add-on. Its results appear under **Sources** when you open a title in **Streams**. |
| ☁️ **RD+** | Connect Real-Debrid and enable **RD+** under **Settings → Streams → Real-Debrid**. A DMM sponsor API key selects Debrid Media Manager. With the key field empty, enabling RD+ shares your Real-Debrid token with StremThru. The selected service receives torrent hashes. Filter by **RD+** for reported cache hits and combine it with quality. Reports can be stale. |
| ⬇️ **Offline viewing** | In **Streams**, choose the download arrow beside a torrent or HTTPS video to keep a local copy in **Movies** or **TV Shows**. The bookmark alone saves the source. Manage copies under **Downloads**. Playback resumes at the same point online and offline. Temporary links may need to be selected again after restarting Kinora. |
| 📱 **Android and Android TV** | The whole app on phones, tablets and TVs: your files, shares and servers, a film screen for touch, music with the screen off, and everything with the remote control on a TV. |
| 🇸🇪 **English and Swedish** | Choose the language under Settings → Interface. |

### Known limitations

- The video plays in a **separate mpv window** by default. Showing it inside the Kinora window is
  experimental and only tested on Linux with X11.
- **Android and Debian-based Linux (amd64)** check GitHub for updates and download the matching package
  automatically. Kinora checks the SHA-256 digest on both platforms and the signing certificate on Android.
  The Linux package is unsigned. You approve installation. Manage updates under **Settings → About**.
- **Windows updates are manual.** Windows warns before running the unsigned installer.
- **The Android app has only been run in emulators,** not yet on a real phone or TV.
- **Movies need a TMDB API key** (free, under Settings → Metadata). TV and music need no key.
- Network shares are tested against Samba, WsgiDAV and minidlna on Linux, **not yet against a
  Windows share or a NAS**.
- The media server is built for 64-bit ARM and tested under emulation, **not yet on a real
  Raspberry Pi**.

## Getting started

### Ready-made packages

From the [latest release](https://github.com/felixarvid2/Kinora/releases):

| System | File | |
| --- | --- | --- |
| Android 8+ | `…_android-arm64.apk` | Open it on the phone and allow the browser to install it. |
| Android TV, 32-bit | `…_android-arm32.apk` | For TVs and boxes that refuse the file above: [how to install it](docs/USER_GUIDE.md#on-a-tv). |
| Windows (64-bit) | `…_x64-setup.exe` | Run it. Everything it needs is inside. |
| Linux x86-64 (Flatpak) | `…_x86_64.flatpak` | `flatpak install --user --bundle ./Kinora_*_x86_64.flatpak` · [Build and permissions](packaging/flatpak/README.md) |
| Ubuntu 24.04 | `…_amd64.deb` | `sudo apt install ./Kinora_1.0.0_amd64.deb` |
| Linux server (x86-64) | `kinora-server_…_amd64.deb` | [Headless server and optional systemd service](docs/LINUX_SERVER.md). |
| Raspberry Pi (64-bit) | `kinora-server_…_linux-arm64` | The media server: [docs/RASPBERRY_PI.md](docs/RASPBERRY_PI.md). |

CI also builds them on every push (**Actions → the latest green `ci` run → Artifacts**; the Android
ones there are unsigned).

Windows shows *Windows protected your PC*, because the installer is not signed: choose **More info →
Run anyway**. To build Kinora yourself instead:

### 1. Install the dependencies

Kinora needs **libmpv** to play and **ffmpeg/ffprobe** to scan, plus **Rust 1.94+** and
**Node.js 20+** to build.

| System | Command |
| --- | --- |
| Debian / Ubuntu | `sudo apt install libmpv-dev ffmpeg libwebkit2gtk-4.1-dev build-essential libssl-dev libayatana-appindicator3-dev librsvg2-dev` |
| Fedora | `sudo dnf install mpv-libs-devel ffmpeg webkit2gtk4.1-devel` (ffmpeg from RPM Fusion) |
| Arch | `sudo pacman -S mpv ffmpeg webkit2gtk-4.1` |
| macOS *(untested)* | `brew install mpv ffmpeg` |
| Windows | The Visual Studio C++ build tools, then `bash scripts/windows-dependencies.sh` (Git Bash): it fetches libmpv, ffmpeg and the Vulkan loader into `src-tauri/windows` |

### 2. Run it

```bash
git clone https://github.com/felixarvid2/Kinora kinora && cd kinora
npm install
npm run tauri dev
```

Open a file directly with `kinora /path/to/film.mkv`. On Windows, building needs
`RUSTFLAGS=-L native=<full path of src-tauri/windows/lib>` and running needs `src-tauri/windows/bin`
on `PATH`; the `windows-package` job in [ci.yml](.github/workflows/ci.yml) shows every step. The Android app: [src-tauri/android/README.md](src-tauri/android/README.md).

<details>
<summary><b>More commands</b></summary>

```bash
npm run dev              # the interface only, in a browser, with sample data
npm test                 # frontend tests (Vitest)
npm run typecheck
cargo test --workspace   # Rust tests (the playback tests need libmpv and ffmpeg)
npm run tauri build      # installers for this platform (deb, AppImage, msi or dmg)
```

| Variable | Purpose |
| --- | --- |
| `KINORA_DATA_DIR` | Keep the database, caches and logs in this folder |
| `KINORA_FFMPEG_DIR` | Folder that holds `ffmpeg` and `ffprobe` |
| `RUST_LOG` | Log filter, e.g. `info,kinora=debug` |

</details>

<details>
<summary><b>Running the media server</b></summary>

```bash
cargo run -p kinora-server -- add-user Ada --admin   # asks for a password (8+ characters)
cargo run -p kinora-server                            # http://127.0.0.1:8686, this computer only
```

In the desktop app on another computer: **Network → Kinora servers → Add server**.

The server listens only on `127.0.0.1` until you pass `--allow-lan --bind 0.0.0.0:8686`, and it
refuses that until an administrator with a password exists. It has no HTTPS: keep it on your home
network and never forward its port to the internet. Running it on a Raspberry Pi, with its own
libraries and a systemd service: [docs/RASPBERRY_PI.md](docs/RASPBERRY_PI.md). Security details:
[TD-14](TECHNICAL_DECISIONS.md#td-14-media-server-phase-6-first-part-built).

</details>

<details>
<summary><b>Where your data lives</b></summary>

Kinora never changes your media files. Its own data is in `~/.local/share/kinora` (Linux),
`~/Library/Application Support/app.Kinora.Kinora` (macOS) or `%APPDATA%\Kinora\Kinora\data`
(Windows). On Android it is in the app's private storage and goes away with the app, so save a backup
first:

- `library.db`: the library, watch state and settings (back it up from Settings → Data & backup)
- `cache/`: thumbnails and artwork, safe to delete; it is rebuilt on the next scan
- `logs/`, `screenshots/`, `backups/`, `plugins/`

</details>

## Documentation

| Read | For |
| --- | --- |
| [User guide](docs/USER_GUIDE.md) | Using Kinora: libraries, playback, shares, the server, plugins, backups |
| [Features](docs/FEATURES.md) | Every feature in detail, and how each one was tested |
| [Roadmap](ROADMAP.md) | What is done and what comes next |
| [Architecture](ARCHITECTURE.md) | Crates, subsystems and data flow |
| [Technical decisions](TECHNICAL_DECISIONS.md) | Why each choice was made, and the alternatives |
| [Server API](docs/SERVER_API.md) | Every route the media server answers, with sign-in, fields and error codes |
| [Database schema](DATABASE_SCHEMA.md) | Every table and why it exists |
| [Contributing](CONTRIBUTING.md) | Setting up, code style and testing rules |
| [Writing a plugin](docs/PLUGINS.md) | The plugin interface and an example |
| [Coding agent](docs/agent/README.md) | The automated agent that works through `docs/agent/BACKLOG.md` |

## Licence

Kinora is licensed under **GPL-3.0-or-later**, because the usual builds of libmpv and FFmpeg are
GPL ([TD-8](TECHNICAL_DECISIONS.md#td-8-licensing) explains this and the LGPL route).

*This product uses the TMDB API but is not endorsed or certified by TMDB.* Metadata also comes from
TVmaze (CC BY-SA), MusicBrainz (CC0) and the Cover Art Archive; the credits are under Settings →
About. Kinora keeps to each provider's rate limits and identifies itself with a User-Agent.
