# Kinora for Flatpak

The x86-64 bundle uses the Kinora executable and Tauri GStreamer plugin from
the Linux package. Flatpak Builder builds libmpv, libplacebo, libXpresent and libass from
pinned sources. GNOME 50 provides WebKitGTK, FFmpeg and ffprobe. The
Freedesktop codecs-extra extension supplies H.264 and HEVC support.

## Build

On a Debian or Ubuntu build machine with the Kinora checkout and a matching
Kinora Debian package, run the following from the repository root.

```sh
sudo apt install flatpak flatpak-builder appstream-compose
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install --user flathub org.gnome.Platform//50 org.gnome.Sdk//50
scripts/build-flatpak.sh target/release/bundle/deb/*.deb
flatpak install --user --bundle target/release/bundle/flatpak/*.flatpak
flatpak run io.github.felixarvid2.Kinora
```

You can also pass the path to a downloaded Kinora .deb as the single
argument. Verify the file against the release checksums first. No system
installation of the Debian package is needed. The build downloads source
archives and Git submodules and caches them under `target/flatpak-builder`.

CI runs `scripts/test-flatpak.sh` under Xvfb and `scripts/test-flatpak.sh --wayland`
under headless Weston with X11 access removed. It decodes a
generated H.264/AAC clip inside the sandbox and checks for a Kinora window,
a working library database and a completed playback entry in the history.
It closes the test instance when finished.

## Installation and updates

The GitHub bundle is installed manually. It uses Flathub for the runtime.
The application itself is not listed there yet. The local packaging files here
are for Kinora's GitHub builds only. They contain AI-assisted changes and must
not be submitted as a Flathub manifest. The upstream maintainer needs to follow
[Flathub's submission process](https://docs.flathub.org/docs/for-app-authors/submission)
and [its AI policy](https://docs.flathub.org/docs/for-app-authors/requirements#generative-ai-policy).

To check availability, run `flatpak remote-info --user flathub io.github.felixarvid2.Kinora`.
Only after publication, install and update the app through the desktop software
manager or run the following commands.

```sh
flatpak install --user flathub io.github.felixarvid2.Kinora
flatpak update --user io.github.felixarvid2.Kinora
```

For an existing GitHub installation, close Kinora and use
`flatpak install --user --reinstall flathub io.github.felixarvid2.Kinora`
after publication. Verify the origin with
`flatpak info --user --show-origin io.github.felixarvid2.Kinora`.
The same app ID preserves the data directory. Keep a backup of the library
before switching builds.

## Permissions

Kinora uses native Wayland where available, with X11 as a fallback.
Both the default mpv window and the embedded player work without XWayland.
Kinora uses DRI for graphics, PulseAudio
for sound, the session keyring for credentials and the network for streaming
and casting. Videos and Music are read-only. Downloads is writable.
Grant extra folders individually in Flatseal or with a user override.

```sh
flatpak override --user --filesystem=/mnt/Films:ro io.github.felixarvid2.Kinora
```

To remove the override, run `flatpak override --user --nofilesystem=/mnt/Films io.github.felixarvid2.Kinora`.

### Desktop portal check

Run `scripts/test-flatpak.sh --portal` inside a logged-in GNOME session
and repeat inside KDE Plasma. This requires a working Documents portal.
The test forwards a temporary file outside the test library, plays it to
completion and verifies the portal path in watch history. The headless
`--wayland` mode separately tests playback without X11. Check hardware
decoding on a machine with a supported GPU and driver.
