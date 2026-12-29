#!/usr/bin/env bash
# Run only on a fresh CI VM with systemd. Exercise the installed package as its service user.
set -euo pipefail
deb=$1
[[ "$(dpkg-deb -f "$deb" Package)" == kinora-server ]]
[[ "$(dpkg-deb -f "$deb" Architecture)" == amd64 ]]
version=$(dpkg-deb -f "$deb" Version)
sudo apt-get install -y "$deb"
systemd-analyze verify kinora-server.service
if systemctl is-active --quiet kinora-server || systemctl is-enabled --quiet kinora-server; then
    echo 'Service started or enabled without consent' >&2
    exit 1
fi
as_server=(sudo -u kinora-server /usr/bin/kinora-server --data-dir /var/lib/kinora-server)
openssl rand -hex 18 | "${as_server[@]}" add-user TestAdmin --admin --password-stdin
sudo systemctl start kinora-server
curl -fsS --retry 8 --retry-connrefused --retry-delay 1 http://127.0.0.1:8686/api/health |
    python3 -c 'import json,sys; assert json.load(sys.stdin) == {"name": "Kinora", "version": sys.argv[1]}' "$version"
sudo systemctl stop kinora-server
sudo dpkg -i "$deb"
"${as_server[@]}" list-users --json | python3 -c 'import json,sys; assert any(u["name"] == "TestAdmin" and u["isAdmin"] for u in json.load(sys.stdin))'
sudo apt-get remove -y kinora-server
test -d /var/lib/kinora-server
