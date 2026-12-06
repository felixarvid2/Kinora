#!/usr/bin/env bash
# Starts a throwaway DLNA media server (minidlna) on port 8200 for the
# network tests. Needs `minidlnad` (apt install minidlna); the system
# service is not used.
#   scripts/dlna-test-server.sh start <media-folder>   # prints the env var
#   scripts/dlna-test-server.sh stop
set -euo pipefail
dir=/tmp/kinora-dlna
case "${1:-}" in
  start)
    media=$(cd "${2:?usage: dlna-test-server.sh start <media-folder>}" && pwd)
    mkdir -p "$dir/db"
    cat > "$dir/minidlna.conf" <<CONF
media_dir=V,$media
port=8200
db_dir=$dir/db
log_dir=$dir
friendly_name=Kinora Test DLNA
inotify=no
CONF
    minidlnad -f "$dir/minidlna.conf" -P "$dir/pid" -R
    # Wait for the scan to finish.
    for _ in $(seq 20); do grep -q "finished" "$dir/minidlna.log" 2>/dev/null && break; sleep 0.5; done
    echo "export KINORA_TEST_DLNA=http://127.0.0.1:8200/rootDesc.xml"
    ;;
  stop)
    [ -f "$dir/pid" ] && kill "$(cat "$dir/pid")" 2>/dev/null || true
    rm -f "$dir/pid"
    ;;
  *)
    echo "usage: $0 start <media-folder> | stop" >&2
    exit 2
    ;;
esac
