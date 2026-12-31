#!/usr/bin/env bash
# Run only on a fresh CI VM with systemd. Exercise the installed package as its service user.
set -euo pipefail
deb=$1
[[ "$(dpkg-deb -f "$deb" Package)" == kinora-server ]]
[[ "$(dpkg-deb -f "$deb" Architecture)" == amd64 ]]
version=$(dpkg-deb -f "$deb" Version)
sudo apt-get install -y "$deb"
systemd-analyze verify kinora-server.service
systemd-analyze verify kinora-server-update.service kinora-server-update.timer
if systemctl is-active --quiet kinora-server-update.timer || systemctl is-enabled --quiet kinora-server-update.timer; then
    echo 'Automatic updates started or enabled without consent' >&2
    exit 1
fi
if systemctl is-active --quiet kinora-server || systemctl is-enabled --quiet kinora-server; then
    echo 'Service started or enabled without consent' >&2
    exit 1
fi
as_server=(sudo -u kinora-server /usr/bin/kinora-server --data-dir /var/lib/kinora-server)
openssl rand -hex 18 | "${as_server[@]}" add-user TestAdmin --admin --password-stdin
"${as_server[@]}" backup
sudo systemctl start kinora-server
curl -fsS --retry 8 --retry-connrefused --retry-delay 1 http://127.0.0.1:8686/api/health |
    python3 -c 'import json,sys; assert json.load(sys.stdin) == {"name": "Kinora", "version": sys.argv[1]}' "${version/\~rc./-rc.}"
sudo systemctl stop kinora-server
# Stopped by systemd, the server must close its database: no change may wait in the WAL.
sudo test -s /var/lib/kinora-server/library.db
sudo test ! -e /var/lib/kinora-server/library.db-wal
sudo dpkg -i "$deb"
"${as_server[@]}" list-users --json | python3 -c 'import json,sys; assert any(u["name"] == "TestAdmin" and u["isAdmin"] for u in json.load(sys.stdin))'
# Use a private test address for both the sender and an isolated Cast receiver.
sudo ip addr add 192.168.248.19/32 dev lo
trap 'sudo ip addr del 192.168.248.19/32 dev lo' EXIT
python3 scripts/test-owned-cast.py /usr/bin/kinora-server 192.168.248.19 --queue
python3 scripts/test-owned-cast.py /usr/bin/kinora-server 192.168.248.19 --queue --copy hevc --fallback
sudo apt-get remove -y kinora-server
test -d /var/lib/kinora-server
