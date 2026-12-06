#!/usr/bin/env bash
# One screen-reader session: runs inside `xvfb-run -a dbus-run-session`.
# Starts the accessibility bus, Kinora and Orca, presses $KEYS ("wait" pauses
# three seconds) and prints what Orca said, one utterance per line.
set -u
OUT=$1
/usr/libexec/at-spi-bus-launcher --launch-immediately &
BUS=$!
sleep 2
"$KINORA_APP" > "$OUT/app.log" 2>&1 &
APP=$!
sleep 12
"$PYTHON" "$(dirname "$0")/orca-wrap.py" "$OUT/orca-debug.out" > "$OUT/orca.log" 2>&1 &
ORCA=$!
sleep 15
WID=$(xdotool search --name '^Kinora$' | head -1)
# There is no window manager: a click gives the window the keyboard.
xdotool mousemove --window "$WID" 700 120 click 1
sleep 1
for k in $KEYS; do
  case $k in
    wait) sleep 3 ;;
    *) xdotool key "$k"; sleep 0.8 ;;
  esac
done
sleep 2
kill $ORCA; sleep 2; kill $APP; wait $ORCA $APP 2>/dev/null; kill $BUS
grep "SPEECH OUTPUT" "$OUT/orca-debug.out" | sed "s/ {'established.*//; s/^.*SPEECH OUTPUT: //" | grep -v "^'tab'$"
