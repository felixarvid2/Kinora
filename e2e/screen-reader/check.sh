#!/usr/bin/env bash
# Screen-reader check with Orca (Linux): runs Kinora under xvfb with the
# accessibility bus, has Orca read it while keys are pressed, and checks what
# Orca said. Needs orca, xdotool, xvfb-run and dbus-run-session; Orca's speech
# goes to speech-dispatcher's silent "dummy" module, and Orca's debug file
# records each utterance.
#
#   e2e/screen-reader/check.sh [path/to/kinora]
#
# The debug build needs the Vite dev server (npm run dev) as for the other
# E2E runs; an installed package or release build does not.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
export KINORA_APP=${1:-$HERE/../../target/debug/kinora}
# Orca runs on the system Python, whose gi bindings it needs.
export PYTHON=${PYTHON:-$(ls /usr/bin/python3.[0-9]* 2>/dev/null | grep -E 'python3\.[0-9]+$' | while read -r p; do "$p" -c 'import gi, pyatspi' 2>/dev/null && echo "$p" && break; done)}
[ -n "$PYTHON" ] || { echo "no Python with gi and pyatspi for Orca"; exit 2; }
OUT=$(mktemp -d)
# A speech-dispatcher of its own (its socket is under the cache folder).
export KINORA_DATA_DIR=$OUT/data XDG_CONFIG_HOME=$OUT/config XDG_CACHE_HOME=$OUT/cache
mkdir -p "$XDG_CONFIG_HOME/speech-dispatcher"
cat > "$XDG_CONFIG_HOME/speech-dispatcher/speechd.conf" <<'CONF'
AudioOutputMethod "libao"
AddModule "dummy" "sd_dummy" ""
DefaultModule dummy
CONF
fail=0
run() {
  pkill -f "speech-dispatcher.*$OUT" 2>/dev/null
  KEYS=$1 timeout 240 xvfb-run -a -s "-screen 0 1600x1000x24" dbus-run-session -- "$HERE/session.sh" "$OUT" 2>>"$OUT/session.log"
}
expect() {
  local said=$1 what=$2
  if ! grep -qx -- "$what" <<<"$said"; then echo "FAIL: Orca did not say $what"; fail=1; fi
}
not_after() {
  local said=$1 first=$2 then=$3
  if grep -A1 -x -- "$first" <<<"$said" | grep -qx -- "$then"; then echo "FAIL: $then came right after $first"; fail=1; fi
}

# 1. Tab through the home page and the sidebar, open Plugins from it.
T14="Tab Tab Tab Tab Tab Tab Tab Tab Tab Tab Tab Tab Tab Tab"
said=$(run "$T14 Return wait Tab Tab")
echo "--- sidebar"; echo "$said"
for w in "'Open URL push button.'" "'Open file push button.'" "'Add a library push button.'" \
  "'Search all libraries entry Search.'" "'Home link.'" "'Movies link.'" "'Plugins link.'"; do
  expect "$said" "$w"
done
# Focus stays in the sidebar after the link is pressed, then goes on to the page.
expect "$said" "'Settings link.'"
expect "$said" "'Install plugin… push button.'"

# 2. A button on the page that opens another page: focus goes to that page,
# whose name Orca reads, and Tab continues from its top.
said=$(run "Tab Tab Tab Return wait Tab")
echo "--- in-page"; echo "$said"
expect "$said" "'landmark Settings.'"
expect "$said" "'Interface link.'"
not_after "$said" "'landmark Settings.'" "'Home link.'"

if [ $fail = 0 ]; then rm -rf "$OUT"; echo "screen reader: ok"; else echo "screen reader: FAILED (logs in $OUT)"; fi
exit $fail
