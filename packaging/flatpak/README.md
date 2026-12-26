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

CI runs `scripts/test-flatpak.sh` in a disposable session. It decodes a
generated H.264/AAC clip inside the sandbox and checks for a Kinora window,
a working library database and a completed playback entry in the history.
It closes the test instance when finished.

## Permissions

Kinora uses X11 or XWayland for embedded video, DRI for graphics, PulseAudio
for sound, the session keyring for credentials and the network for streaming
and casting. Videos and Music are read-only. Downloads is writable.
Grant extra folders individually in Flatseal or with a user override.

```sh
flatpak override --user --filesystem=/mnt/Films:ro io.github.felixarvid2.Kinora
```

To remove the override, run `flatpak override --user --nofilesystem=/mnt/Films io.github.felixarvid2.Kinora`.
