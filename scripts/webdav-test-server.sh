#!/usr/bin/env bash
# Starts a throwaway WebDAV server (WsgiDAV) on 127.0.0.1:8090 for the
# network tests. Needs Python 3; WsgiDAV is installed into a virtualenv.
#   scripts/webdav-test-server.sh start <media-folder>   # prints the env vars
#   scripts/webdav-test-server.sh stop
# The folder is served read-only at /media for user "kinora", password "test-pass".
set -euo pipefail
dir=/tmp/kinora-webdav
case "${1:-}" in
  start)
    media=$(cd "${2:?usage: webdav-test-server.sh start <media-folder>}" && pwd)
    mkdir -p "$dir"
    [ -x "$dir/venv/bin/wsgidav" ] || { python3 -m venv "$dir/venv" && "$dir/venv/bin/pip" install -q wsgidav cheroot; }
    cat > "$dir/wsgidav.yaml" <<CONF
host: 127.0.0.1
port: 8090
provider_mapping:
  "/media":
    root: $media
    readonly: true
http_authenticator:
  domain_controller: null
  accept_basic: true
  accept_digest: false
  default_to_digest: false
simple_dc:
  user_mapping:
    "*":
      "kinora":
        password: "test-pass"
CONF
    nohup "$dir/venv/bin/wsgidav" --config "$dir/wsgidav.yaml" > "$dir/log" 2>&1 &
    echo $! > "$dir/pid"
    sleep 2
    echo "export KINORA_TEST_DAV=http://127.0.0.1:8090/media KINORA_TEST_DAV_USER=kinora KINORA_TEST_DAV_PASSWORD=test-pass"
    ;;
  stop)
    [ -f "$dir/pid" ] && kill "$(cat "$dir/pid")" 2>/dev/null || true
    rm -f "$dir/pid"
    ;;
  *) echo "usage: $0 start <media-folder> | stop" >&2; exit 2 ;;
esac
