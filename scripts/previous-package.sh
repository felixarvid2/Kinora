#!/usr/bin/env bash
# Pin the exact public baseline before installing it on disposable CI runners.
set -euo pipefail
case "$1" in
  x86_64.flatpak) digest=96e42ee043d4024976467f46efc80a45da4951cd7853b117d5211106dde03988 ;;
  amd64.deb) digest=e2131d04c74a549442ec4921f006313f5b172c3b32fda72db36f19ab6a8a232e ;;
  x64-setup.exe) digest=88755a24c1b023bee24a9b1f539a158ce5a9c7431518d077676f43d59af53c34 ;;
  android-x86_64.apk) digest=34ce41e14190e8495b17cda136b7e6c19912d1ef856bd5e41a9ea0bf11f3f9d6 ;;
  *) exit 2 ;;
esac
curl -fsSL --retry 4 "https://github.com/felixarvid2/Kinora/releases/download/v3.9.0/Kinora_3.9.0_$1" -o "$2"
echo "$digest  $2" | sha256sum -c -
