# Real-app end-to-end test

`library.mjs` drives the real Kinora binary (real libmpv, ffprobe, SQLite and
WebKitGTK webview) through [tauri-driver](https://v2.tauri.app/develop/tests/webdriver/).
It creates two libraries over IPC, waits for the scans, then checks through the
UI that the grids, thumbnails, season page, Play button, history and the home
page work. Linux only (tauri-driver has no macOS support).

```bash
sudo apt install webkit2gtk-driver xvfb ffmpeg
cargo install tauri-driver --locked
cargo build -p kinora                 # debug build loads the UI from the dev server
npm run dev &                         # Vite on :1420
E=$(mktemp -d) && e2e/make-fixtures.sh "$E"
KINORA_DATA_DIR="$E/data" xvfb-run -a tauri-driver &
node e2e/library.mjs "$E"             # exits non-zero and prints FAIL: lines on failure
```

Folder pickers are native dialogs WebDriver cannot reach, which is why
libraries are created with `invoke` rather than by clicking.
