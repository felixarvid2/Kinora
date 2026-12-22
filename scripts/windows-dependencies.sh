#!/usr/bin/env bash
# Fetch what Kinora needs beside it on Windows (x64) into src-tauri/windows/:
#
#   bin/       libmpv-2.dll, vulkan-1.dll (libmpv does not load without it),
#              ffmpeg.exe, ffprobe.exe and licenses/, which the installer takes
#   lib/       mpv.lib, for linking
#
# Every download is a fixed version, checked against its SHA-256 below. To
# update one, change its version and checksum, and THIRD-PARTY.txt.
#
# Run it in Git Bash with 7z and the Visual Studio build tools installed.
set -euo pipefail
cd "$(dirname "$0")/../src-tauri/windows"

MPV=mpv-dev-x86_64-20261108-git-55d3feb45c.7z
MPV_SHA=7c147cb7ceaba717414e782ef4398de728f679db6e86daaa8aeb175670cb7994
FFMPEG=ffmpeg-9.1-essentials_build
FFMPEG_SHA=835b9a733445ba7a56a37a26cf7bde84e2f3ce7da2a8ec984276bb2abb1b922c
VULKAN=1.4.370.0
VULKAN_SHA=c6da9e9a9cd77302e93fa4d1c5e1bbe7587abad80108d5dbebebe0d9ee9dd82f

mkdir -p downloads
fetch() { # file sha256 url...
  local file="downloads/$1" sha="$2" url
  shift 2
  for url in "" "$@"; do
    [ -z "$url" ] || curl -fsSL --retry 3 --max-time 300 -o "$file" "$url" || continue
    if [ -f "$file" ] && echo "$sha *$file" | sha256sum -c --status; then return; fi
  done
  echo "$file could not be downloaded with the expected checksum" >&2
  exit 1
}
fetch mpv.7z "$MPV_SHA" "https://downloads.sourceforge.net/project/mpv-player-windows/libmpv/$MPV"
fetch ffmpeg.7z "$FFMPEG_SHA" \
  "https://www.gyan.dev/ffmpeg/builds/packages/$FFMPEG.7z" \
  "https://github.com/GyanD/codexffmpeg/releases/download/9.1/$FFMPEG.7z"
fetch vulkan.zip "$VULKAN_SHA" \
  "https://sdk.lunarg.com/sdk/download/$VULKAN/windows/vulkan-runtime-components.zip"

rm -rf bin lib
mkdir -p bin/licenses lib
7z e -y -obin downloads/mpv.7z libmpv-2.dll > /dev/null
7z e -y -obin downloads/ffmpeg.7z "$FFMPEG/bin/ffmpeg.exe" "$FFMPEG/bin/ffprobe.exe" > /dev/null
7z e -y -obin/licenses downloads/ffmpeg.7z "$FFMPEG/LICENSE" > /dev/null
mv bin/licenses/LICENSE bin/licenses/GPL-3.0.txt
V="VulkanRT-X64-$VULKAN-Components"
7z e -y -obin downloads/vulkan.zip "$V/x64/vulkan-1.dll" > /dev/null
7z e -y -obin/licenses downloads/vulkan.zip "$V/VulkanRT-License.txt" > /dev/null
cp THIRD-PARTY.txt bin/licenses/

if [ "${1:-}" != "--no-lib" ]; then
  vswhere="/c/Program Files (x86)/Microsoft Visual Studio/Installer/vswhere.exe"
  lib=$("$vswhere" -latest -products '*' -find 'VC\Tools\MSVC\**\bin\Hostx64\x64\lib.exe' | tail -1 | tr -d '\r')
  "$lib" -nologo -machine:x64 -def:mpv.def -out:lib/mpv.lib
fi
ls -l bin bin/licenses lib
