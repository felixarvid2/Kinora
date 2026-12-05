#!/usr/bin/env bash
# Creates a small movie and TV library of generated clips in $1/media.
set -euo pipefail
dir=${1:?usage: make-fixtures.sh <dir>}
mk() { mkdir -p "$(dirname "$dir/media/$1")"; ffmpeg -loglevel error -y -f lavfi -i "testsrc2=size=1280x720:rate=24:duration=$2" -f lavfi -i "sine=frequency=$3:duration=$2" -c:v libx264 -preset ultrafast -c:a aac -shortest "$dir/media/$1"; }
mk "Movies/Harbour Lights (2019)/Harbour Lights (2019).mkv" 8 440
mk "Movies/Paper.Satellites.2016.1080p.BluRay.x264.mkv" 6 550
mk "TV/Northern Lights/Season 01/Northern.Lights.S01E01.Pilot.mkv" 5 330
mk "TV/Northern Lights/Season 01/Northern.Lights.S01E02.mkv" 5 360
mkdir -p "$dir/data"
