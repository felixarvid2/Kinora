#!/usr/bin/env bash
# Package the very same executable and GStreamer plugin as the Linux CI job.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
if [[ $# != 1 ]]; then
  echo "Usage: scripts/build-flatpak.sh path/to/Kinora_amd64.deb" >&2
  exit 2
fi
deb=$1
id=io.github.felixarvid2.Kinora
version=$(dpkg-deb -f "$deb" Version)
[[ $(dpkg-deb -f "$deb" Package) == kinora && $(dpkg-deb -f "$deb" Architecture) == amd64 ]]
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(~rc\.[1-9][0-9]?)?$ && $(uname -m) == x86_64 ]]
version=${version/\~rc./-rc.}
out="$root/target/release/bundle/flatpak"
mkdir -p "$out"
# Flatpak Builder keys its module cache by the path to the manifest.
work="$root/target/flatpak-stage"
mkdir "$work"
trap 'rm -rf "$work"' EXIT
dpkg-deb -x "$deb" "$work/deb"
cp "$root/packaging/flatpak/$id."* "$work/"
mkdir "$work/payload"
cp "$work/deb/usr/bin/kinora" "$work/deb/usr/lib/Kinora/gstreamer-1.0/libgsttauriasset.so" "$root/LICENSE" "$work/payload/"
cp "$root/src-tauri/icons/128x128@2x.png" "$work/payload/icon.png"
sed -i "s/@VERSION@/$version/g; s/@DATE@/$(date -u +%F)/g" "$work/$id.metainfo.xml"
cd "$work"
flatpak-builder --disable-rofiles-fuse --default-branch=stable --state-dir="$root/target/flatpak-builder" \
  --repo=repo build "$id.yaml"
flatpak build-bundle --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo \
  repo "$out/Kinora_${version}_x86_64.flatpak" "$id" stable
