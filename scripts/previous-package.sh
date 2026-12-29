#!/usr/bin/env bash
# Pin the exact public baseline before installing it on disposable CI runners.
set -euo pipefail
case "$1" in
  x86_64.flatpak) digest=ea14c405d6d8cf6e811bdd0f3af6cc8f5962d14db534dfa631cee7f3c66deb07 ;;
  amd64.deb) digest=ed9587d97a8d72765b0c2f8bcebd758ee21c63805873a30e363848a005808edc ;;
  x64-setup.exe) digest=5ebf46dfb752e99c78804c07debffaab59bfc071a271635325f8ba84779ea349 ;;
  android-x86_64.apk) digest=536c0d71276c3f5878f5f7feced75b0a51932b3e4300e9d720726f7fac598abc ;;
  *) exit 2 ;;
esac
curl -fsSL --retry 4 "https://github.com/felixarvid2/Kinora/releases/download/v2.9.1/Kinora_2.9.1_$1" -o "$2"
echo "$digest  $2" | sha256sum -c -
