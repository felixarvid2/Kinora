# Kinora server on x86-64 Linux

Install the **kinora-server** package on a Debian 13 or Ubuntu 24.04 amd64 host.
The separate **Kinora** package is the desktop client. The packages can coexist.
The server includes a CLI, FFmpeg as a dependency and an optional systemd service.
For ARM64 see the [Raspberry Pi instructions](RASPBERRY_PI.md).

## Start a home server

Download the server .deb from the [release](https://github.com/felixarvid2/Kinora/releases)
and check its SHA-256 against the release checksum. In the download directory,
replace VERSION with the version number.

```sh
sudo apt install ./kinora-server_VERSION_amd64.deb
sudo -u kinora-server kinora-server --data-dir /var/lib/kinora-server add-user Ada --admin
sudo -u kinora-server kinora-server --data-dir /var/lib/kinora-server add-library Films --kind movies /mnt/media/Films
sudo systemctl enable --now kinora-server
curl http://127.0.0.1:8686/api/health
```

The service stays disabled until you start it. The initial address only accepts
local connections. The service account needs read access to the files and
permission to traverse the parent directories. The service scans libraries at
startup and hourly. You can also run `kinora-server --help` or run the CLI as
your own user without systemd. In that case the default database is the one
used by your desktop app.

## Watch in a browser or invite another viewer (v3.9)

Open the server address in a current browser, sign in and choose **Library**.
You can search, browse movies and series, resume an item or play the next
episode. This player uses the scanned server library. A web session has no
access to the native app's local library, stream add-ons or saved credentials.

**Automatic** tries a supported original file. For incompatible videos choose
**Server · adaptive** or **Server · 480p**. Conversion needs FFmpeg and a
scanned duration. The server encodes the requested four-second intervals,
including on a seek. Selecting a particular audio stream or picture subtitle
also uses conversion. Embedded text and adjacent SRT, WebVTT, ASS and SSA
files can be shown as text. Native HLS or a local copy of
[HLS.js](../crates/kinora-server/web/vendor/README.md) handles converted video.
Allow first-party cookies for playback. Network connections should use HTTPS.
Reverse proxies must preserve `Set-Cookie`, `Cookie`, byte ranges and the
`/web-play/` path as well as `/api/`, `/web/` and `/`.

1. Start a video and choose **Watch together**. Share the ten-character code
   privately with viewers who have accounts on this server.
2. Each viewer chooses **Library → Join a room** and enters the code. Each
   browser loads the same file with its own sign-in. If the browser blocks
   autoplay, press **Start playback**.
3. Use the host player to play, pause, seek or change speed. Guests follow
   the host and can choose their own languages, volume and quality. Progress
   belongs to each account. Choose separate accounts for separate histories.
4. **Leave room** returns a guest to independent playback. **End room**
   disconnects all guests. Losing the host pauses the shared clock after
   six seconds and closes the room after 90 seconds of inactivity.

A room accommodates eight viewers including the host and lasts at most
eight hours. Each converted stream uses server encoding capacity. Use a
browser-compatible original when a low-power server is busy.

## Open the dashboard and protect your library

Visit [the local server](http://127.0.0.1:8686/) and sign in with the
administrator account. On a network use a trusted HTTPS reverse proxy.
The dashboard shows active streams, sign-ins, host CPU, server memory and
outgoing response traffic. Use **Accounts** to create a viewer or change
their role. A role change signs the account out everywhere. You can also
end one sign-in or stop a server-controlled Cast session.

Under **Video encoding**, choose Intel Quick Sync, NVIDIA NVENC, AMD or
Intel VA-API, or CPU. **Test** encodes a short generated video. **Test and
use** applies a successful result until restart. A failed trial preserves
the current choice. Set `--hw-encoder` to persist your preferred encoder.
For VA-API the service user needs access to its render device.

**Back up now** writes a verified SQLite snapshot. To run daily and keep
fourteen copies, add `--backup-every 24 --keep-backups 14` to
`KINORA_SERVER_OPTIONS`. The first run is due on startup if there is no
recent copy. The default destination is `backups` under the data directory.
Choose another private, writable volume with `--backup-dir`. For systemd
allow that directory under `ReadWritePaths` in a service override.
The server checks database integrity before rotating old copies. It removes
active session credentials from the copy. Protect the files because accounts,
password hashes and viewing history are included. Keep a second copy off the
host. Back up the media, proxy configuration and credentials separately.

To restore, stop Kinora Server and any desktop client using that data
directory. Preserve the current database and its WAL and SHM files together
in a different directory. Copy the chosen snapshot into place under the
original database name, with the original service ownership and owner-only
permissions. Start the server and sign in again.

## Docker and Compose on Linux

The [Compose project](../compose.yaml) builds from this checkout with Docker
Compose v2 and BuildKit. The build reuses downloaded Cargo packages. Make
sure container user 10001 can read the folder containing the films. Run
these commands at the project root.

```sh
export KINORA_MEDIA=/mnt/media/Films
docker compose build server
docker compose run --rm server add-user Ada --admin
docker compose run --rm server add-library Films --kind movies /media
docker compose up -d
docker compose ps
curl -f http://127.0.0.1:8686/api/health
```

If your network uses an HTTPS proxy with a private certificate authority,
use the following build command in place of `docker compose build server`.
Supply a PEM bundle of trusted public CA certificates. BuildKit mounts
the bundle for Cargo during compilation only. The runtime keeps its
standard CA store. On other networks the normal build needs no secret.

```sh
docker build --secret id=cargo_ca,src=/etc/ssl/certs/ca-certificates.crt \
  -f packaging/server/Dockerfile -t kinora-server:local .
```

Keep the media directory mounted read-only. The named volumes `library`
and `snapshots` persist across container replacement. The image scans at
startup and hourly, and takes daily backups. Set `KINORA_LISTEN` to the
host's private LAN IP when other devices need direct access. Do this only
after creating an administrator. The default publishes on loopback.
Keep both environment settings when running Compose commands.

The default bridge supports browsing and streaming. For server-owned Cast
on Linux the server must advertise a reachable LAN address. Use host
networking on a trusted LAN and remove the port mapping in a local override.
That also lets a same-host HTTPS proxy reach the server through loopback.
Passing a GPU is optional. For VA-API or Quick Sync, map the appropriate
render device under `/dev/dri` and add its numeric group using `group_add`.
For NVENC use the NVIDIA Container Toolkit with video capabilities.
Check the result in **Video encoding**. To update a source build, check out
the desired release, then run `docker compose up --build -d`.

## Optional automatic updates on Debian amd64

The Debian package ships a disabled timer. Check for a newer stable release
or opt into overnight installation with the following commands.

```sh
/usr/lib/kinora-server/kinora-server-update
sudo systemctl enable --now kinora-server-update.timer
systemctl list-timers kinora-server-update.timer
```

This option assumes the package's standard data directory and service name.
It trusts the official GitHub release repository. The updater verifies the
GitHub asset digests, the release checksum and the Debian package name,
version and architecture. It skips release candidates and downgrades.
It stops a running service, creates a checked database snapshot under
`/var/lib/kinora-server/upgrade-backups` as the service user, installs the
package with APT and starts the service again if it was previously running.
A failed backup cancels installation. Schedule an update window because
active streams can stop. To opt out, run
`sudo systemctl disable --now kinora-server-update.timer`. Check the last
run with `journalctl -u kinora-server-update.service`. An administrator can
also run `kinora-server backup` under the service account.

## Connect a phone or another computer

After creating the password-protected administrator, edit
`/etc/default/kinora-server` on a trusted network and set

```sh
KINORA_SERVER_OPTIONS="--scan-every 60 --bind 0.0.0.0:8686 --allow-lan"
```

Run `sudo systemctl restart kinora-server`. In Kinora open **Network → Kinora
servers → Add server** and enter the server address, for example
`http://192.168.1.20:8686`. Restrict access to your LAN. The server serves
HTTP. Never forward port 8686 to the internet. Use a trusted HTTPS reverse
proxy for sensitive links. Torrent casting needs a separate opt-in with
`--allow-torrent-cast` and makes the server IP visible to peers.

Server Cast keeps torrent data in `cache/transcode/torrent` under the
server data directory. With the Debian package this is under
`/var/lib/kinora-server`. Check available disk space there, especially
on a Raspberry Pi with a small SD card.

## RD+ over HTTPS

For a server-owned RD+ Cast session, sign in from Kinora using an HTTPS
address whose certificate the client trusts. The proxy must run on the
server and forward to loopback. Keep the LAN listener above so the TV can
still fetch its short-lived HLS segments directly. Restrict both listeners
to your home network. The phone and server need the same public IP.

Development builds keep up to 8 MiB of recent RD media bytes in memory
for each server Cast input. Adjacent segments can reuse a pending HTTPS
response for eight seconds when the next byte and end offset both match.
The cache belongs to one input and disappears with the session. It does
not persist media, credentials or signed links on disk.

For example, adapt this nginx server block to the server's LAN address,
a hostname you control with local DNS, and the paths of its certificate and
key. Use a valid certificate for that hostname. Keep verification enabled.

```nginx
server {
    listen 192.168.1.20:443 ssl;
    server_name kinora.example.net;
    ssl_certificate /etc/ssl/kinora/fullchain.pem;
    ssl_certificate_key /etc/ssl/kinora/privkey.pem;
    client_max_body_size 16m;
    access_log off;

    location / {
        proxy_set_header Host 127.0.0.1:8686;
        proxy_set_header X-Forwarded-Proto https;
        proxy_buffering off;
        proxy_pass http://127.0.0.1:8686;
    }
}
```

Check with `sudo nginx -t`, reload nginx, and verify
`curl https://kinora.example.net/api/health` from the client network.
Use the same HTTPS address under **Add server**. Keep proxy request bodies
out of logs. Cast sends the temporary Real-Debrid media link. The app
keeps its provider API key on the device. By default a fresh link may
require opening **TV remote** and choosing the source again.

For optional help, open the trusted server's HTTPS page and sign in to
your own account. Choose **RD+ permissions**. Supply your own Real-Debrid
API token there and enable renewal, next episodes or both. The server
operator has access to that process and the token has provider-wide
privileges. Only use a server you trust. Kinora stores this grant in
memory for at most four hours. Use the same public IP for both devices.

Choose the permissions again when you select this server for Cast.
The server can only play matching episodes that are ready in your account.
Use **Stop after this video** for one session. **Revoke access** in the
browser, signing out there, or **Revoke RD+ permissions for this account**
on the TV remote stops future use. See the [limits and API](SERVER_API.md#real-debrid-permissions).

If the phone still offers only local RD+ playback, check that the saved
login starts with `https://`. If handoff fails, check that nginx forwards
to loopback and **sets** the HTTPS header itself. Keep the LAN listener
enabled for the TV. A loopback-only server cannot advertise a route to it.

Developers can run `python3 scripts/test-rd-https.py target/debug/kinora-server LAN_IP`
from the repository root on an isolated Linux test machine after building
the server. Use a private IPv4 address assigned to that machine. The test
requires nginx, OpenSSL and the app's Rust build dependencies. It starts
a temporary LAN server and a loopback proxy using the configuration above.
Only the child client trusts its test certificate. It exercises the app's
login, handoff and recovery from an invalid link at 29:00 without a real
account or a TV.

## Upgrade or remove

Stop the service and back up the whole `/var/lib/kinora-server` folder and
`/etc/default/kinora-server` before an upgrade. Up to 4.0.0 the latest changes
could be in `library.db-wal` instead of `library.db`. Install the new package with
`apt` as above, start the service again and check `/api/health`. Check
`journalctl -u kinora-server` for problems. To roll back, stop the service,
reinstall the matching old package, delete `library.db-wal` and
`library.db-shm` if they are there, restore its backup with the original
permissions and restart. `sudo apt remove kinora-server` removes the program
and leaves the database on disk.
