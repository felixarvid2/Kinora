#!/usr/bin/env bash
# Run in CI's disposable X11 session, with the freshly installed user bundle.
set -euo pipefail
id=io.github.felixarvid2.Kinora
work=$(mktemp -d)
cleanup() {
  if [[ -s "$work/instance" ]]; then
    flatpak kill "$(cat "$work/instance")" 2>/dev/null || true
  fi
  rm -rf "$work"
}
trap cleanup EXIT

# Exercise both the bundled player and the runtime's command-line tools.
ffmpeg -loglevel error -f lavfi -i testsrc2=size=320x180:rate=15 -f lavfi -i sine \
  -t 10 -c:v libx264 -c:a aac "$work/test.mkv"
flatpak run --user --filesystem="$work:ro" --command=sh "$id" -ec '
  ffprobe -v error -show_entries stream=codec_name "$1"
  ffmpeg -v error -xerror -i "$1" -map 0:v -map 0:a -f null -
' sh "$work/test.mkv"

flatpak run --user --instance-id-fd=3 --env=RUST_LOG=info --filesystem="$work" --env=KINORA_DATA_DIR="$work" \
  "$id" "$work/test.mkv" 3>"$work/instance" >"$work/output" 2>&1 &
pid=$!
# Verify completed playback in the isolated test library.
played() {
  python3 - "$work" <<'PYTHON'
import sqlite3
import sys
from pathlib import Path

root = Path(sys.argv[1])
db = sqlite3.connect((root / "library.db").as_uri() + "?mode=ro", uri=True)
played = db.execute(
    "SELECT 1 FROM watch_history WHERE location = ? AND position_ms >= 9000 AND completed = 1",
    (str(root / "test.mkv"),),
).fetchone()
sys.exit(0 if played else 1)
PYTHON
}

for i in {1..75}; do
  kill -0 "$pid" 2>/dev/null || break
  if grep -qs 'library database ready' "$work"/logs/* &&
     played && xwininfo -root -tree | grep -i 'Kinora'; then
    echo 'Kinora opened the library and finished playing the test clip.'
    exit 0
  fi
  sleep 1
done
cat "$work/output" "$work"/logs/* || true
exit 1
