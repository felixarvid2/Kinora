# Kinora's media server on a Raspberry Pi

A Raspberry Pi can hold your library and serve it to Kinora on your other
computers. The Pi runs only `kinora-server`, with no screen and no desktop
app. It finds and scans its libraries itself, and runs as a service that
starts with the Pi.

## What to expect

- **Which Pi:** a Raspberry Pi 4 or 5 with 2 GB of memory or more, running
  **Raspberry Pi OS (64-bit)**, Lite is enough. A Pi 3 with the 64-bit OS
  works for files your computers can play as they are. Only 64-bit ARM
  (`aarch64`) is built and tested; the 32-bit OS is not supported.
- **Playing directly costs the Pi almost nothing.** When a computer can play
  a file as it is, the Pi only sends it, at full quality.
- **Encoding is the limit.** A lower quality (for a slow connection, or a
  format the other computer cannot play) means encoding on the Pi's
  processor. The service below allows one such stream at a time, at most
  720 lines (`--max-transcodes 1 --max-transcode-height 720`). On a Pi 4
  you can try its hardware encoder instead (see
  [Hardware encoding](#hardware-encoding-pi-4)); the Pi 5 has none.
- **Casting from the Pi** sends H.264 up to 1080p to the TV as it is, with
  the selected text subtitles, and does not count as encoding. Other formats,
  such as HEVC, are encoded in short segments on request, and a Pi 4 may be
  too slow for them. Torrents being cast are kept on the disk that holds
  `/var/lib/kinora` until the session ends, so leave room for the whole film.
- **Storage:** a USB disk, or a share on a NAS mounted by the Pi (see
  below). Avoid keeping the library on the SD card.

## 1. Get `kinora-server` for the Pi

There are no installers yet. Use one of these:

- **From CI:** every build of the repository makes a
  `kinora-server-linux-arm64` artifact (Actions → the run → Artifacts). It
  is the binary; unzip it and copy it to the Pi.
- **Build on the Pi** (takes a while on a Pi 4):

  ```bash
  sudo apt install build-essential pkg-config libssl-dev libdbus-1-dev
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
  git clone https://github.com/felixarvid2/Kinora && cd Kinora
  cargo build --release -p kinora-server   # target/release/kinora-server
  ```

- **Cross-compile on an x86-64 Ubuntu or Debian computer:**

  ```bash
  sudo dpkg --add-architecture arm64      # then add an arm64 package source
  sudo apt install gcc-aarch64-linux-gnu libssl-dev:arm64 libdbus-1-dev:arm64
  rustup target add aarch64-unknown-linux-gnu
  CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc \
  PKG_CONFIG_ALLOW_CROSS=1 PKG_CONFIG_PATH=/usr/lib/aarch64-linux-gnu/pkgconfig \
    cargo build --release -p kinora-server --target aarch64-unknown-linux-gnu
  ```

  On Ubuntu, arm64 packages come from `ports.ubuntu.com`, not the usual
  mirror.

The Pi also needs ffmpeg, which reads your files and does the encoding:

```bash
sudo apt install ffmpeg
```

## 2. Make the media reachable

A USB disk, mounted at the same place on every start. Find its UUID with
`lsblk -f` and add a line to `/etc/fstab`:

```
UUID=1234-ABCD  /mnt/media  exfat  defaults,nofail,uid=0,gid=0,umask=022  0  0
```

A share on a NAS (SMB/CIFS), read-only. Put the account in a file only root
can read:

```bash
sudo apt install cifs-utils
sudo install -m 0600 /dev/null /etc/kinora-nas.cred
sudoedit /etc/kinora-nas.cred     # username=… and password=… lines
```

```
//nas.local/media  /mnt/nas  cifs  ro,credentials=/etc/kinora-nas.cred,nofail,_netdev,x-systemd.automount  0  0
```

Then run `sudo mount -a`. The server only reads your media and never
changes it. (Unlike the desktop app, the server does not reach shares
itself: on a Pi without a desktop there is no keychain to keep the password
in, so the system mounts the share.)

## 3. Install the service

```bash
sudo install -m 0755 kinora-server /usr/local/bin/
sudo useradd --system --home-dir /var/lib/kinora --shell /usr/sbin/nologin kinora
sudo install -d -o kinora -g kinora -m 0750 /var/lib/kinora
```

Every command below runs as that user, on its data folder:

```bash
alias kinora='sudo -u kinora KINORA_DATA_DIR=/var/lib/kinora kinora-server'
kinora add-user Ada --admin            # asks for a password (8+ characters)
kinora add-library Films --kind movies /mnt/media/Films
kinora add-library Series --kind tv /mnt/media/Series /mnt/nas/TV
kinora add-library Music --kind music /mnt/media/Music
kinora scan                            # the first scan; can take a while
```

The kind is one of `movies`, `tv`, `anime`, `music`, `home_videos` and
`other`. `list-libraries`, `remove-library NAME` and `scan NAME` manage them
later.

For a script, `kinora list-users --json` and `kinora list-libraries --json`
print one JSON array instead of the lines. A user has `id`, `name`,
`isAdmin`, `createdAt` and `hasPassword`; a library has `id`, `name`,
`kind`, `folders` (their full paths) and `scannable` (`false` for a
library with a folder on a share, which only the desktop app scans, so
`scan` leaves it alone).

Titles, descriptions and posters come from NFO files and images next to
your media, and online:

```bash
kinora match                           # look up what has no metadata yet
kinora match --retry --language sv-SE  # try again what found nothing, in Swedish
```

Shows are looked up on TVmaze and music on MusicBrainz, without a key.
Films are looked up on TMDB only with an API key of your own (free for
personal use, from themoviedb.org). Keep it out of the command line, where
every user of the Pi can read it: put it in a file only root can read, which
the service loads:

```bash
sudo install -d -m 0755 /etc/kinora
sudo install -m 0600 /dev/null /etc/kinora/kinora-server.env
sudoedit /etc/kinora/kinora-server.env    # KINORA_TMDB_API_KEY=your key
```

(For a single `kinora match` by hand, pass it the same way:
`sudo -u kinora env KINORA_DATA_DIR=/var/lib/kinora KINORA_TMDB_API_KEY=… kinora-server match`.)
The data stays under each source's terms: TVmaze's is CC BY-SA, and the
Kinora app shows the sources' attribution.

Then start the service, which also starts with the Pi:

```bash
sudo cp packaging/raspberry-pi/kinora-server.service /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now kinora-server
systemctl status kinora-server         # "listening on http://0.0.0.0:8686"
journalctl -u kinora-server -f         # its log
```

The service ([packaging/raspberry-pi/kinora-server.service](../packaging/raspberry-pi/kinora-server.service))
listens on the local network, scans the libraries at start and then every
hour (`--scan-every 60`), looks up metadata for new items after each scan
(`--match`; remove it to keep the Pi offline), and limits encoding as
described above. It runs as
the `kinora` user, may write only to `/var/lib/kinora`, and sees the rest of
the system read-only. It will not start until an administrator exists:
`--allow-lan` is refused without one.

### Hardware encoding (Pi 4)

The Pi 4 has an H.264 encoder (V4L2) that takes the work off the processor.
To try it, add the drop-in that lets the service reach the video devices
and turns it on:

```bash
sudo install -D -m 0644 packaging/raspberry-pi/hardware-encoder.conf \
    /etc/systemd/system/kinora-server.service.d/hardware-encoder.conf
sudo systemctl daemon-reload
sudo systemctl restart kinora-server
journalctl -u kinora-server | grep -i encod
```

The log says `encoding video with h264_v4l2m2m (hardware)` when the
encoder passed the server's trial at start (one second of a test picture),
or why it was not used, and the server then encodes on the processor as
before. If a stream fails with the hardware encoder, the server starts it
again on the processor and keeps to the processor until it restarts.
**This has not been tried on a real Pi yet**: only the fallback has been
tested (on machines without the encoder).

The drop-in ([hardware-encoder.conf](../packaging/raspberry-pi/hardware-encoder.conf))
opens only the video devices to the service and adds it to the `video`
group; everything else stays as in the main unit. Without systemd, the same
is `--hw-encoder v4l2m2m` (or `KINORA_HW_ENCODER=v4l2m2m`).

## 4. Connect from your computers

In Kinora on another computer: **Network → Kinora servers → Add server**,
with the address `http://raspberrypi.local:8686` (or the Pi's IP address)
and the account you made. The [user guide](USER_GUIDE.md#kinora-on-other-devices-the-media-server)
describes what you can do from there. Add more accounts with
`kinora add-user NAME`; each has their own progress and favourites.

## Every command and option

With the `kinora` alias from section 3 these run on the service's data
folder. `kinora-server --help` prints the same.

| Command | What it does |
| --- | --- |
| `serve` | Run the server; what it does without a command. Takes the options in the next table. |
| `add-user NAME` | Make an account. `--admin` lets it manage accounts; `--password-stdin` reads the password from standard input instead of asking, for a script. |
| `set-password NAME` | Change an account's password and sign it out everywhere. Also takes `--password-stdin`. |
| `delete-user NAME` | Delete an account with its progress, favourites and playlists. |
| `list-users` | The accounts; `--json` for a script. |
| `backup` | Write one checked database snapshot. Takes `--backup-dir` and `--keep-backups`. |
| `add-library NAME FOLDER...` | Make a library of one or more local folders. `--kind` says what is in it. |
| `remove-library NAME` | Remove a library. Your files are not touched. |
| `list-libraries` | The libraries and their folders; `--json` for a script. |
| `scan [NAME]` | Scan one library, or all. `--no-thumbnails` skips making pictures from the videos, which is the slow part on a Pi. |
| `match [NAME]` | Look up titles, descriptions and posters for one library, or all. `--retry` asks again about what found nothing; `--language TAG` is the language (default `en-US`). |

| Option for `serve` | What it does |
| --- | --- |
| `--bind ADDRESS:PORT` | Where to listen (default `127.0.0.1:8686`, this computer only). |
| `--allow-torrent-cast` | Allow signed-in users to start public BitTorrent playback on the server. Peers see this server’s IP address. Leave off on untrusted networks. |
| `--allow-lan` | Needed to listen on anything but this computer. Refused until an administrator exists. |
| `--allow-host NAME` | Also answer to this name. IP addresses, `localhost`, names without dots and names ending in `.local`, `.home.arpa`, `.lan` or `.internal` always work. Can be given several times. |
| `--max-transcodes N` | Streams encoded at the same time (default 3; the service uses 1). |
| `--max-transcode-height LINES` | The tallest picture to encode (the service uses 720). |
| `--hw-encoder KIND` | Encode with the graphics hardware; see [Hardware encoding](#hardware-encoding-pi-4). |
| `--scan-every MINUTES` | Scan at start and then this often. |
| `--backup-every HOURS` | Save a checked server database snapshot every 1 to 8760 hours. The default is manual. |
| `--backup-dir PATH` | Store server snapshots here. The default is the backups directory under the data directory. |
| `--keep-backups N` | Keep 1 to 365 verified server snapshots. Defaults to seven. |
| `--match` | Look up metadata after each of those scans, in the language `--language TAG` gives. |

| Option for every command | What it does |
| --- | --- |
| `--data-dir DIR` | The data folder, instead of `KINORA_DATA_DIR`. |

## Keep it on your home network

The server does not use HTTPS. Do not forward port 8686 on your router, and
do not put the Pi in the router's DMZ. To reach your library from outside,
use a VPN to your home network (WireGuard, for instance) rather than opening
the server to the internet.

## Updating and backing up

- **Update:** replace `/usr/local/bin/kinora-server` and run
  `sudo systemctl restart kinora-server`. The database is upgraded on start.
- **Back up** libraries, accounts and progress with the service stopped:

  ```bash
  sudo systemctl stop kinora-server
  sudo sh -c 'umask 077; cd /var/lib/kinora && tar -czf /root/kinora-backup.tar.gz library.db*'
  sudo systemctl start kinora-server
  ```

  Include every file that starts with `library.db`. Up to 4.0.0 the
  server could leave its latest changes in `library.db-wal` when it was
  stopped, so a copy of `library.db` alone may lack them. The next backup
  replaces this file; copy it to another machine to keep it.
- **Restore** that backup. This replaces the current library:

  ```bash
  sudo systemctl stop kinora-server
  sudo sh -c 'cd /var/lib/kinora && rm -f library.db-wal library.db-shm && tar -xzf /root/kinora-backup.tar.gz'
  sudo systemctl start kinora-server
  ```

## What has been tested

- The server, database, library and media crates, built for 64-bit ARM and
  run under emulation (qemu), and built and tested on GitHub's 64-bit ARM
  machines on every push.
- `kinora-server match` against the real TVmaze: a show, its season and
  episode get titles, descriptions and a poster (an opt-in test, as it
  depends on the service), both as a PC build and as the 64-bit ARM build
  under emulation.
- The steps of section 3, as the `kinora` user: an administrator, a
  library, the service's exact command, a scan at start, signing in and
  streaming over the network address.
- The `--json` arrays: the `cli.rs` tests drive the binary and read a user,
  an empty list, a library with a local folder and one with a folder on a
  share back as JSON.
- The hardware encoder's fallback: an encoder whose device is missing is
  refused at start with ffmpeg's reason, and one that fails a stream is
  replaced by the processor's for that stream and after. `systemd-analyze
  verify` accepts the unit with the hardware-encoder drop-in.
- **Not tested yet:** a real Raspberry Pi; the service under systemd itself
  (only `systemd-analyze verify`), so its sandbox settings have not been
  seen working; encoding speed on a Pi; the Pi 4's hardware encoder.
