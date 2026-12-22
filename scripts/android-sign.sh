#!/usr/bin/env bash
# Sign an Android package for release (src-tauri/android/README.md).
#   scripts/android-sign.sh <unsigned.apk> <signed.apk> <release.jks>
# The password is asked for, or read from the file KINORA_KEY_PASSWORD_FILE names.
set -euo pipefail
unsigned="${1:?unsigned.apk}" signed="${2:?signed.apk}" key="${3:?release.jks}"
: "${ANDROID_HOME:?set ANDROID_HOME to the Android SDK}"
tools=$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -1)
aligned=$(mktemp --suffix=.apk)
trap 'rm -f "$aligned"' EXIT
"$tools/zipalign" -P 16 -f 4 "$unsigned" "$aligned"
"$tools/apksigner" sign --ks "$key" ${KINORA_KEY_PASSWORD_FILE:+--ks-pass "file:$KINORA_KEY_PASSWORD_FILE"} --out "$signed" "$aligned"
"$tools/apksigner" verify --print-certs "$signed"
