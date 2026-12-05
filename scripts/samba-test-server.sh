#!/usr/bin/env bash
# Starts a throwaway Samba server on 127.0.0.1:4455 for the network tests
# (Linux, needs root for smbpasswd and smbd; Samba from the distribution).
#   scripts/samba-test-server.sh start <media-folder>   # prints the env vars
#   scripts/samba-test-server.sh stop
# The share "media" is read-only, for user "kinora" with password "test-pass".
set -euo pipefail
dir=/tmp/kinora-samba
case "${1:-}" in
  start)
    media=${2:?usage: samba-test-server.sh start <media-folder>}
    mkdir -p "$dir"/{run,lock,state,cache,private,ncalrpc} /srv/kinora-smb
    cp -r "$media"/. /srv/kinora-smb/
    chmod -R a+rX /srv/kinora-smb
    cat > "$dir/smb.conf" <<CONF
[global]
  server role = standalone server
  smb ports = 4455
  bind interfaces only = yes
  interfaces = lo
  pid directory = $dir/run
  lock directory = $dir/lock
  state directory = $dir/state
  cache directory = $dir/cache
  private dir = $dir/private
  ncalrpc dir = $dir/ncalrpc
  log file = $dir/log.%m
  map to guest = never
  server min protocol = SMB2_10
  disable netbios = yes
[media]
  path = /srv/kinora-smb
  read only = yes
  valid users = kinora
CONF
    id kinora >/dev/null 2>&1 || useradd -M -s /usr/sbin/nologin kinora
    printf 'test-pass\ntest-pass\n' | smbpasswd -c "$dir/smb.conf" -s -a kinora >/dev/null
    setsid smbd -s "$dir/smb.conf" -F --no-process-group > "$dir/smbd.out" 2>&1 < /dev/null &
    for _ in $(seq 20); do (echo > /dev/tcp/127.0.0.1/4455) 2>/dev/null && break; sleep 0.25; done
    echo "export KINORA_TEST_SMB=smb://127.0.0.1:4455/media KINORA_TEST_SMB_USER=kinora KINORA_TEST_SMB_PASSWORD=test-pass"
    ;;
  stop)
    pkill -f "smbd -s $dir/smb.conf" || true
    ;;
  *) echo "usage: $0 start <media-folder> | stop" >&2; exit 2 ;;
esac
