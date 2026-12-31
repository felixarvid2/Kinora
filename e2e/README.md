# Real-app end-to-end test

`library.mjs` drives the real Kinora binary (real libmpv, ffprobe, SQLite and
WebKitGTK webview) through [tauri-driver](https://v2.tauri.app/develop/tests/webdriver/).
It creates two libraries over IPC, waits for the scans and the metadata run,
then checks through the UI that these work:

- grids, thumbnails and a local `poster.jpg` next to a movie
- the TV show matched live against TVmaze (title, year, episode titles, poster);
  this part needs network access to api.tvmaze.com
- the fix-match dialog listing TVmaze results, and the match hint on an
  unmatched movie
- the Play button, history, and the queue: an episode queues the show, the
  next episode starts by itself when the first ends, and previous goes back
- a collection created through the UI and filled from the "Add to" menu, a
  smart collection, a playlist with a show, a movie and a loose file,
  reordering, M3U export and re-import, a smart playlist, and playing a
  playlist through the queue
- global search from the sidebar box
- plugins: the fixtures build the plugin host's test plugin (needs the
  `wasm32-unknown-unknown` Rust target); the test reads its manifest,
  refuses a grant it did not ask for and an install under another id,
  installs it with nothing granted, checks the Plugins page, applies its
  "Fix match" result, refreshes that item (the plugin is asked again and the
  match kept), lets automatic matching match another film through it, turns
  it off and removes it
- network locations, when `KINORA_TEST_SMB` (and `KINORA_TEST_SMB_USER`,
  `KINORA_TEST_SMB_PASSWORD`) point at a test share such as the one
  `scripts/samba-test-server.sh` starts: a wrong password is reported, the
  dialog tests and saves a location, the share is browsed, a file plays
  through the stream proxy and resumes by its `smb://` address, the password
  is in the keychain and nowhere in the data folder, a share folder added to
  a new library is scanned (NFO plot, local poster, probed files) and plays,
  and removing the location deletes the keychain entry and leaves the
  library's items in place, marked missing. The share should hold the
  fixture media (`cp -r "$E/media/." <share folder>`). Run the driver and
  the test inside a D-Bus session with an unlocked keyring, for example
  `dbus-run-session -- bash -c 'echo -n pw | gnome-keyring-daemon --unlock --components=secrets; …'`
- WebDAV locations, when `KINORA_TEST_DAV` (and `KINORA_TEST_DAV_USER`,
  `KINORA_TEST_DAV_PASSWORD`) point at a server such as the one
  `scripts/webdav-test-server.sh` starts over the same fixture media: a
  wrong password is reported, the share is browsed, a file plays and resumes
  by its `http://` address, a folder added to a new library is scanned, the
  password is nowhere in the data folder, and the location is removed.
- a Kinora server, when `target/debug/kinora-server` is built: the test
  adds an account and starts the server over the app's own data folder on
  127.0.0.1:18686, then signs in through the Network page (a wrong password
  first), checks the films with cached posters and the TV library, plays a
  film over HTTP with the token, checks the position reached the server and
  that the stream refuses a request without a token, downloads the film
  through its panel, checks the copy on the Downloads page and plays it,
  removes the copy, checks that "Playing now" stays hidden for an account
  that is not an administrator, streams the film at 480p (the resume point, film time
  and length checked), downloads a 480p copy the server converts and checks it
  with ffprobe, checks that the password is nowhere in the data folder,
  and removes the server
- DLNA media servers, when `KINORA_TEST_DLNA` is set and a server such as
  the one `scripts/dlna-test-server.sh` starts is running over the fixture
  media: the Network page finds it, its folders open, a film plays queued
  with its sibling under the server's title, history keeps that title, and
  reopening it resumes.
- the home page
- the interface in Swedish, chosen in Settings, and back to English
- subtitle plugins: the subtitle test plugin is installed with a grant for
  a local file server (127.0.0.1:18691), a film is played and paused, and
  "Find subtitles…" in the player must list its six results and load the
  chosen one as a selected external track; a page offered as a subtitle and
  an id no search offered are refused
- accessibility: axe-core (from `node_modules`) on eleven pages with content
  in the dark and the light theme, and Tab pressed through three pages, every
  stop needing a visible focus and a name
- a large library: 550 films are written straight into the database (with
  `python3`), and the movie grid must show the right count, load 200 at a
  time as it scrolls and reach every film; with `kinora-server` built, the
  same library is served on 127.0.0.1:18687 and its grid must show the
  server's total and reach every film through "Load more"; 500 more films then take a smart collection and
  a smart playlist past their 1000-item limit, and their pages must list
  1000 and say how many match; a search for those films must show the best
  24 and say that 500 match

`e2e/csp.mjs` checks the content security policy, which only a build with
the frontend embedded has (Vite's dev server sends none):

```bash
npm run build && cargo build -p kinora --features tauri/custom-protocol
xvfb-run -a tauri-driver &   # with KINORA_DATA_DIR set to an empty folder
node e2e/csp.mjs
```

It serves a real image from 127.0.0.1:18690 and checks that the app refuses
to load it or fetch it, that it does load a `data:` image, that `eval` of a
string and a script from another host are refused, and that Open Streams, once
installed, runs on the Streams page. Rebuild without the feature before running
`library.mjs`, which injects axe-core with `eval`.

Linux only (tauri-driver has no macOS support). Screenshots of each step are
written to the fixture folder.

```bash
sudo apt install webkit2gtk-driver xvfb ffmpeg
cargo install tauri-driver --locked
cargo build -p kinora                 # debug build loads the UI from the dev server
npm run dev &                         # Vite on :1420
E=$(mktemp -d) && e2e/make-fixtures.sh "$E"
# $E/bin holds a stand-in xdg-open that records links instead of opening them
PATH="$E/bin:$PATH" KINORA_DATA_DIR="$E/data" xvfb-run -a tauri-driver &
node e2e/library.mjs "$E"             # exits non-zero and prints FAIL: lines on failure
```

Folder pickers and file dialogs are native dialogs WebDriver cannot reach,
which is why libraries are created, and M3U files exported and imported, with
`invoke` rather than by clicking.

## Embedded video (Linux, X11)

`embedded.mjs` chooses "Embedded" in the settings, plays a test picture and
compares what the X display shows (`import -window root`, ImageMagick) with
the webview's own screenshot, where the video area is a black box: on the
Now playing page they must differ (mpv's picture is there), and with the
speed menu open or on another page they must match (the video window is
hidden). Run it like `library.mjs`, under `xvfb-run` with tauri-driver:

```bash
xvfb-run -a -s "-screen 0 1600x1000x24" tauri-driver &
node e2e/embedded.mjs "$(mktemp -d)"
```

The run has shown a black picture in most attempts since the afternoon of 6
December 2026 in the development container, also on a tree without that
day's later changes: mpv's window is there, mapped at the right place and
size, but nothing is drawn in it. The cause has not been found yet.

## Screen reader (Linux, Orca)

`screen-reader/check.sh` starts Kinora under xvfb with the accessibility
bus, runs Orca with its debug log, presses keys with xdotool and checks what
Orca said: the names of buttons, links and the search box while tabbing
through the home page and the sidebar, that focus stays on a sidebar link
after it opens a page, and that a button that opens another page leaves
focus on that page, read by name ("landmark Settings"). It needs `orca`,
`xdotool`, `xvfb-run` and `dbus-run-session`, and a Python with the gi and
pyatspi bindings (the system's; the script finds it). Orca's speech goes to
speech-dispatcher's silent module.

```bash
e2e/screen-reader/check.sh                   # the debug build, with npm run dev running
e2e/screen-reader/check.sh /usr/bin/kinora   # an installed package
```

### Local profile lock

With the development server and tauri-driver running, use a fresh, empty
data directory for both launches. The test checks the native data path
before it creates a test PIN. It records the locked view in `locked.png`
and removes the test PIN after unlocking.

```sh
E=$(mktemp -d)
export KINORA_DATA_DIR="$E/data"
node e2e/profile.mjs create "$E"
# Start tauri-driver again here if it exited with the first session.
node e2e/profile.mjs open "$E"
```
