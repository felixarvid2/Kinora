# Kinora Server 2.9.0 for Linux x86-64

This standalone package installs the headless server on Ubuntu 24.04 or Debian 13
(amd64). The desktop and Android apps are distributed separately. New remote
controls and profile sync require a matching Kinora client.

- The paired server can keep a Cast session playing, save progress and advance
  its library queue while the phone is closed. Rejoin it from another device
  signed in to the same account. External subtitles and audio delay are supported.
- Optional profile sync shares the queue, episode progress, language preferences
  and subtitle variants. Provider keys, local file paths and source URLs stay
  out of profile sync.
- RD+ handoff needs a trusted local HTTPS reverse proxy. The temporary link may
  expire and require a new selection on the phone. Torrent casting is opt-in.

## Install

Download both assets into one directory. Back up your existing data before
upgrading. In that directory run

```sh
sha256sum -c kinora-server_2.9.0_amd64.deb.sha256
sudo apt install ./kinora-server_2.9.0_amd64.deb
```

The service is disabled initially and listens on loopback by default.
Follow the [setup guide](https://github.com/felixarvid2/Kinora/blob/server-v2.9.0/docs/LINUX_SERVER.md)
to create an administrator, add media folders and enable the service.

The package test installs, starts, reinstalls and removes the service on
Ubuntu 24.04. Cast tests use a simulated receiver and generated media.
No physical receiver or live RD+ account was used.
