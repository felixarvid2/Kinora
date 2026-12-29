#!/usr/bin/env bash
# Use the caller's X11 display or start an isolated Wayland compositor.
set -euo pipefail
id=io.github.felixarvid2.Kinora
work=${2:-$(mktemp -d)}
keep_work=${2:-}
weston_pid=
media=
cleanup() {
  if [[ -s "$work/instance" ]]; then
    flatpak kill "$(cat "$work/instance")" 2>/dev/null || true
    wait "$pid" || true
  fi
  if [[ -n "$weston_pid" ]]; then
    kill "$weston_pid" 2>/dev/null || true
    wait "$weston_pid" 2>/dev/null || true
  fi
  if [[ -z "${keep_work:-}" ]]; then rm -rf "$work"; fi
  if [[ -n "${media:-}" ]]; then rm -rf "$media"; fi
}
trap cleanup EXIT

display_args=()
if [[ ${1:-} == --wayland ]]; then
  unset DISPLAY
  export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-"$work/runtime"}
  if [[ ! -d "$XDG_RUNTIME_DIR" ]]; then mkdir -m700 "$XDG_RUNTIME_DIR"; fi
  export WAYLAND_DISPLAY="wayland-kinora-$$"
  weston --no-config --backend=headless-backend.so --shell=kiosk-shell.so \
    --socket="$WAYLAND_DISPLAY" --idle-time=0 --width=1440 --height=960 >"$work/weston.log" 2>&1 &
  weston_pid=$!
  for _ in {1..100}; do
    [[ -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" ]] && break
    kill -0 "$weston_pid" 2>/dev/null || { cat "$work/weston.log"; exit 1; }
    sleep 0.1
  done
  [[ -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" ]] || { cat "$work/weston.log"; exit 1; }
  display_args=(--nosocket=x11 --env=GDK_BACKEND=wayland --env=WAYLAND_DEBUG=client)
fi

window_visible() {
  if [[ -n "$weston_pid" ]]; then
    grep -qs 'native Wayland video area ready' "$work"/logs/* &&
      [[ $(grep -Fc "set_app_id(\"$id\")" "$work/output") -ge 2 ]] &&
      grep -Fq 'set_title("Kinora")' "$work/output" &&
      grep -q 'xdg_toplevel.*set_title(.*test.mkv' "$work/output"
  elif [[ ${portal:-} == yes ]]; then
    # The portal path is checked in the playback database below.
    return 0
  else
    xwininfo -root -tree | grep -i 'Kinora'
  fi
}

# Exercise both the bundled player and the runtime's command-line tools.
ffmpeg -loglevel error -f lavfi -i testsrc2=size=320x180:rate=15 -f lavfi -i sine \
  -t 10 -c:v libx264 -c:a aac "$work/test.mkv"
flatpak run --user --filesystem="$work:ro" --command=sh "$id" -ec '
  ffprobe -v error -show_entries stream=codec_name "$1"
  ffmpeg -v error -xerror -i "$1" -map 0:v -map 0:a -f null -
' sh "$work/test.mkv"

portal=no
input=("$work/test.mkv")
if [[ ${1:-} == --portal ]]; then
  # Exercise the desktop's real Documents portal. Keep the media outside
  # both the disposable data directory and all permanent filesystem grants.
  media=$(mktemp -d)
  mv "$work/test.mkv" "$media/"
  portal=yes
  display_args+=(--file-forwarding)
  input=(@@ "$media/test.mkv" @@)
fi
previous=0
# A staged restore replaces the entire database before playback.
if [[ -f "$work/library.db" ]]; then
  db="$work/library.db"
  if [[ -f "$db.restore" ]]; then db="$db.restore"; fi
  previous=$(python3 -c 'import sqlite3,sys; print(sqlite3.connect(sys.argv[1]).execute("select coalesce(max(rowid),0) from watch_history").fetchone()[0])' "$db")
fi
flatpak run --user --instance-id-fd=3 "${display_args[@]}" --env=RUST_LOG=info --filesystem="$work" --env=KINORA_DATA_DIR="$work" \
  "$id" "${input[@]}" 3>"$work/instance" >"$work/output" 2>&1 &
pid=$!
# Verify completed playback in the isolated test library.
played() {
  python3 - "$work" "$portal" "$previous" <<'PYTHON'
import sqlite3
import sys
from pathlib import Path

root = Path(sys.argv[1])
db = sqlite3.connect((root / "library.db").as_uri() + "?mode=ro", uri=True)
if sys.argv[2] == "yes":
    played = db.execute(
        "SELECT 1 FROM watch_history WHERE location GLOB '/run/user/*/doc/*/test.mkv' AND position_ms >= 9000 AND completed = 1"
    ).fetchone()
else:
    played = db.execute(
        "SELECT 1 FROM watch_history WHERE rowid > ? AND location = ? AND position_ms >= 9000 AND completed = 1",
        (int(sys.argv[3]), str(root / "test.mkv")),
    ).fetchone()
sys.exit(0 if played else 1)
PYTHON
}

for i in {1..75}; do
  kill -0 "$pid" 2>/dev/null || break
  if [[ ! -e "$work/library.db.restore" ]] &&
     grep -qs 'library database ready' "$work"/logs/* &&
     played && window_visible; then
    echo 'Kinora opened the library and finished playing the test clip.'
    exit 0
  fi
  sleep 1
done
tail -n 100 "$work/output" "$work"/logs/* || true
exit 1
