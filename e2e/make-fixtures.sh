#!/usr/bin/env bash
# Creates a small movie and TV library of generated clips in $1/media.
set -euo pipefail
dir=${1:?usage: make-fixtures.sh <dir>}
mk() { mkdir -p "$(dirname "$dir/media/$1")"; ffmpeg -loglevel error -y -f lavfi -i "testsrc2=size=1280x720:rate=24:duration=$2" -f lavfi -i "sine=frequency=$3:duration=$2" -c:v libx264 -preset ultrafast -c:a aac -shortest "$dir/media/$1"; }
mk "Movies/Harbour Lights (2019)/Harbour Lights (2019).mkv" 8 440
mkv() { mkdir -p "$(dirname "$dir/media/$1")"; ffmpeg -loglevel error -y -f lavfi -i "testsrc2=size=640x360:rate=24:duration=$2" -f lavfi -i "sine=frequency=$3:duration=$2" -c:v libx264 -preset ultrafast -c:a aac -shortest "$dir/media/$1"; }
# A second, smaller version of the same movie.
mkv "Movies/Harbour Lights (2019)/Harbour Lights (2019) - 360p.mkv" 8 440
mk "Movies/Paper.Satellites.2016.1080p.BluRay.x264.mkv" 6 550
mk "TV/Northern Lights/Season 01/Northern.Lights.S01E01.Pilot.mkv" 5 330
mk "TV/Northern Lights/Season 01/Northern.Lights.S01E02.mkv" 5 360
# Local artwork next to a movie (poster.jpg), as Kodi/Plex/Jellyfin read it.
ffmpeg -loglevel error -y -f lavfi -i "color=c=0x1d6f6a:s=400x600" -frames:v 1 "$dir/media/Movies/Harbour Lights (2019)/poster.jpg"
# A Kodi NFO beside a movie: its plot, genre and tagline win over providers.
cat > "$dir/media/Movies/Paper.Satellites.2016.1080p.BluRay.x264.nfo" <<'NFO'
<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<movie>
  <title>Paper Satellites</title>
  <year>2016</year>
  <plot>Two amateur astronomers build a satellite out of paper &amp; glue.</plot>
  <tagline>Hand-folded orbit</tagline>
  <genre>Kitchen-sink Science</genre>
  <director>Ada Folder</director>
  <set>Sky Stories</set>
</movie>
NFO
# Both movies belong to one movie set (a series), one through movie.nfo in
# its own folder (shared by its two versions).
cat > "$dir/media/Movies/Harbour Lights (2019)/movie.nfo" <<'NFO'
<movie><set><name>Sky Stories</name></set></movie>
NFO
mkdir -p "$dir/data"
# A plugin: the host's test guest (answers a search with the title it was
# given), wrapped as a component, asking for one network host.
root=$(cd "$(dirname "$0")/.." && pwd)
cargo build -q --release --target wasm32-unknown-unknown --manifest-path "$root/crates/kinora-plugins/tests/guest/Cargo.toml" --target-dir "$root/target/plugin-guests"
mkdir -p "$dir/plugin"
(cd "$root" && cargo run -q -p kinora-plugins --example pack -- target/plugin-guests/wasm32-unknown-unknown/release/kinora_test_guest.wasm "$dir/plugin/plugin.wasm")
cat > "$dir/plugin/kinora-plugin.toml" <<'TOML'
id = "org.kinora.e2e"
name = "Echo films"
version = "1.0.0"
description = "Answers with the title it was asked for."
author = "Kinora tests"
api = "0.1"
kind = "metadata-provider"
component = "plugin.wasm"

[permissions]
network = ["images.example.org"]
TOML
# A subtitle plugin (the host's subtitle test guest) allowed to reach a local
# file server on 127.0.0.1:18691, and the files it offers.
cargo build -q --release --target wasm32-unknown-unknown --manifest-path "$root/crates/kinora-plugins/tests/subtitle-guest/Cargo.toml" --target-dir "$root/target/plugin-guests"
mkdir -p "$dir/subplugin" "$dir/subs"
(cd "$root" && cargo run -q -p kinora-plugins --example pack -- target/plugin-guests/wasm32-unknown-unknown/release/kinora_test_subtitle_guest.wasm "$dir/subplugin/plugin.wasm")
cat > "$dir/subplugin/kinora-plugin.toml" <<'TOML'
id = "org.kinora.e2e-subs"
name = "Test subtitles"
version = "1.0.0"
description = "Offers the subtitles of a local test server."
author = "Kinora tests"
api = "0.1"
kind = "subtitle-provider"
component = "plugin.wasm"

[permissions]
network = ["127.0.0.1:18691"]
TOML
printf '1\n00:00:00,000 --> 00:00:30,000\nKinora test subtitle\n' > "$dir/subs/good.srt"
printf '<html><body>Not found</body></html>' > "$dir/subs/page.srt"
# An item action plugin (crates/kinora-plugins/tests/action-guest), with no
# permissions at all.
cargo build -q --release --target wasm32-unknown-unknown --manifest-path "$root/crates/kinora-plugins/tests/action-guest/Cargo.toml" --target-dir "$root/target/plugin-guests"
mkdir -p "$dir/actionplugin"
(cd "$root" && cargo run -q -p kinora-plugins --example pack -- target/plugin-guests/wasm32-unknown-unknown/release/kinora_test_action_guest.wasm "$dir/actionplugin/plugin.wasm")
cat > "$dir/actionplugin/kinora-plugin.toml" <<'TOML'
id = "org.kinora.e2e-actions"
name = "Test actions"
version = "1.0.0"
description = "Offers a link, a message and actions that misbehave."
author = "Kinora tests"
api = "0.1"
kind = "item-actions"
component = "plugin.wasm"
TOML
# Stands in for the browser: records the links Kinora asks it to open.
mkdir -p "$dir/bin"
cat > "$dir/bin/xdg-open" <<SH
#!/bin/sh
printf '%s\n' "\$1" >> "$dir/opened.txt"
SH
chmod +x "$dir/bin/xdg-open"
