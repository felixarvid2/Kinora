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
mkdir -p "$dir/data"
