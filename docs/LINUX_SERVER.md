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

## Upgrade or remove

Stop the service and back up `/var/lib/kinora-server` and
`/etc/default/kinora-server` before an upgrade. Install the new package with
`apt` as above, start the service again and check `/api/health`. Check
`journalctl -u kinora-server` for problems. To roll back, stop the service,
reinstall the matching old package, restore its backup with the original
permissions and restart. `sudo apt remove kinora-server` removes the program
and leaves the database on disk.
