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
out of logs. Only the temporary Real-Debrid media link is shared with this
server. A fresh link may require opening **TV remote** on a phone and
choosing the source again. Your provider API key stays on your device.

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

Stop the service and back up `/var/lib/kinora-server` and
`/etc/default/kinora-server` before an upgrade. Install the new package with
`apt` as above, start the service again and check `/api/health`. Check
`journalctl -u kinora-server` for problems. To roll back, stop the service,
reinstall the matching old package, restore its backup with the original
permissions and restart. `sudo apt remove kinora-server` removes the program
and leaves the database on disk.
