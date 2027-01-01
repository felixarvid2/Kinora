# Kinora user guide

*[Den här guiden på svenska](USER_GUIDE.sv.md)*

This guide is for people who use Kinora. For building it from source see the
[README](../README.md); for writing plugins see [PLUGINS.md](PLUGINS.md).

Kinora is in early development. Everything described here exists and has
been tested; where something has only been tried in a limited way, the guide
says so.

![Kinora's home page: continue watching, next up and recently added films](images/home.webp)

*The screenshots in this guide show the sample library of the browser
preview (invented titles, generated title cards); the application looks the
same with your own files.*

## Installing

**Windows (64-bit):** a setup program with everything Kinora needs inside,
libmpv and ffmpeg included. Download the file that ends in `x64-setup.exe` from
the [releases](https://github.com/felixarvid2/Kinora/releases) and run it. It
installs Kinora for your own account, without administrator
rights. Windows warns that the publisher is unknown, because the program is
not signed: choose **More info → Run anyway**. Remove it like any other app,
under Settings → Apps in Windows. There is no automatic update yet.

**Android 8 or later (phones, tablets and TVs):** an app as an `.apk` file, with
libmpv and ffmpeg inside. Open the
[releases](https://github.com/felixarvid2/Kinora/releases) on the phone and
download the file that ends in `arm64.apk` (`x86_64.apk` is for Chromebooks and
emulators with an Intel or AMD processor). Android asks whether the browser may
install apps, because this one does not come from a store. Install a new version
over the old one to keep your library. Official Android builds check GitHub
on startup and every six hours while Kinora is open. They download the APK
for your device, including over mobile data, and verify its checksum and
Kinora signature. Tap **Install** to open Android's installer. If Android
asks for permission, allow Kinora to install apps, return and tap **Install**
again. You can postpone installation, check manually or turn automatic
downloads off under **Settings → About**. See [Kinora on Android](#kinora-on-android), and
how to install it on a TV under [On a TV](#on-a-tv).

**Ubuntu 24.04 and other Debian-based systems (amd64)** use a `.deb` package.
Get the file ending in `_amd64.deb` from the
[releases](https://github.com/felixarvid2/Kinora/releases) and open it with
your package installer. To build and install from source instead, run these
commands in the project folder.

```bash
npm install
npx tauri build --bundles deb
sudo apt install ./target/release/bundle/deb/Kinora_*_amd64.deb
```

Kinora checks GitHub at startup and every six hours while open, reusing
recent results. It downloads the newer package, verifies GitHub's SHA-256
checksum and checks the package name, architecture and version. The package
is unsigned. Click **Install**, confirm in your package installer and restart
Kinora. Under **Settings → About** you can check manually, disable automatic
downloads or find the downloaded file. If your desktop opens an archive
manager, open the file with a package installer or run
`sudo apt install ./Kinora_amd64.deb` in the folder shown there.

**Linux with Flatpak (x86-64)** supports Wayland and X11 in builds after v1.0.0. The v1.0.0 download requires X11 or XWayland. Run these commands in the folder containing the downloaded bundle.

```bash
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install --user --bundle ./Kinora_*_x86_64.flatpak
flatpak run io.github.felixarvid2.Kinora
```

Flatpak downloads the GNOME runtime from Flathub. Kinora has a separate
library, read access to Videos and Music, and write access to Downloads.
Grant access to [additional folders](../packaging/flatpak/README.md#permissions)
with Flatseal or a user override. To update Kinora, close the app, download
the next `.flatpak` and repeat the install command. The automatic Debian
updater is disabled in Flatpak.

Elsewhere Kinora is built from source: the
[README](../README.md#1-install-the-dependencies) lists what each system needs
(libmpv and ffmpeg, plus the usual build tools) and the commands to build
and start it.

- **Linux** is where the whole application is built and tested, including
  the installed `.deb` (Ubuntu 24.04).
- **Windows:** the setup program is installed and used by an automatic test,
  which scans a folder and plays a film. That machine has no sound and no
  graphics card, and Kinora has not been tried on ordinary computers yet.
- **macOS:** every part except playback (which needs libmpv) is compiled and
  tested there by CI. The application itself has not yet been run there.

## Playing something straight away

- **A file:** press **Ctrl+O**, or start Kinora with a file
  (`kinora /path/to/film.mkv`).
- **A stream:** paste an `http(s)://` or HLS address into **Stream URL** on the
  **Network** page.

Video plays in its own player window (mpv). On Linux under Wayland or X11 you can show
it inside Kinora instead, on the **Now playing** page (Settings → Playback →
Video display → Embedded, experimental). On Wayland, embedded playback uses
software rendering at up to 1920 × 1080. Choose a separate window for higher
resolutions or if playback stutters. The **Now playing** page and the bar at
the bottom of the main window control it. The controls cover:

- **Basics:** pause, seek, frame steps, speed (0.1–8×) and volume (up to 150 %).
- **Tracks:** audio and subtitle tracks, external subtitle files (up to 32 beside
  a video, by name and language), and subtitle and audio delay.
- **Navigation:** chapters, A–B repeat, screenshots (saved in the
  `screenshots` folder), aspect ratio, fullscreen and always on top.
- **Picture:** brightness, contrast, saturation, gamma and hue.

Kinora remembers where you stopped, with the tracks and delays you chose, and
continues from there next time; unfinished items are listed under *Continue
watching* on the home page. Once you pass the *watched* threshold (90 % by
default, Settings → Playback) the item counts as watched.

Open a title in **Streams** and choose **Save series to TV Shows** or
**Save to Movies**. Tap its poster under **From Streams** in your library
to open the description, episodes and sources. A green check marks watched
episodes. A progress bar and elapsed time show where you stopped, even if
you switch sources for the same episode. Removing the link keeps your
history and downloads.

Tap a **Continue watching** card to resume. Kinora prefers a downloaded copy,
then tries the same file in a public torrent, a fresh link to the same
Real-Debrid file or a saved HTTPS address. Opening a torrent can expose your
IP address to peers. Use the list button on the card to choose a different
source directly. Older entries may need one more source selection.
Your position carries over.

When Kinora knows both runtimes and they differ by at least 30 seconds,
you can choose where to resume. This also happens if your saved time is
at or beyond the new ending. The suggestion uses the percentage watched.
For example, 29 minutes into an hour becomes 24:10 in a 50-minute cut.
Kinora also asks when the filename suggests a different edition, such as
*Extended*, or when the chapter count changes or a chapter moves by more
than five seconds. Chapter checks require both files to have chapters and
a previous checkpoint that includes chapter times.

Select **Preview scene** for a still at the proposed time. Adjust the
slider or use the ten-second buttons to see nearby scenes. You can also
return to the saved time if it fits in this cut. Confirm when you find
the right scene. **Cancel** keeps your previous position. Previews require
thumbnails to be enabled and a source that supports a separate read.

### Choose tracks for a series or a single episode

Open the audio or subtitle menu to see the language and role, such as
**Swedish · Dubbed** or **English · Hearing impaired**. Kinora matches
these details when track numbers change. When several embedded tracks
lack language tags, compare subtitle samples or pause and listen to six
seconds of audio before choosing a track. Samples require local playback
and a seekable source. Image-based subtitles may have no text sample.

Changes normally apply to the series. Turn on **Save changes for this
episode only** before changing audio, primary or secondary subtitles,
or timing. You can also select **Off**. These exceptions stay with your
profile on this device when you reopen the episode. Turn the switch off
to clear them. If a replacement lacks the requested subtitle variant, you
can choose a substitute for this playback without changing the series
preference.

When an RD+ source in Streams expires, Kinora looks for fresh results
for the same film or episode. With automatic selection, Kinora can also
switch sources during local playback. It saves your place and checks known
audio and subtitle languages before continuing. For manual selections or
when no alternative matches, tap **Choose another source**. RD+ reflects the provider’s cache reports. Kinora checks
the video when you select it. Use **Refresh RD+** to check again or
**Show all sources** to include other options. Kinora never starts a local
torrent as a fallback for a failed RD+ link.

**Skip intro** and **Skip credits** appear in the player and on your phone
while casting. Kinora uses named chapters in the file. With online metadata
enabled it can also ask IntroDB for timestamps using the IMDb ID and, for
episodes, the season and episode numbers. Timings can vary between cuts.
Without markers, show the controls to jump ahead 90 seconds early in an
episode or to the displayed time near the end. Kinora only jumps when you
press the button.

Stream cards can show an episode still, backdrop or poster from the catalogue.
If artwork is missing or online metadata is off, Kinora can take a frame from
a local video or a cached torrent file. You can turn this off with
**Generate thumbnails** under **Settings → Libraries**.

### One-tap playback in Streams

Open a title and select **Play now** or **Resume**. For a series, Kinora
suggests the most recent unfinished episode, then the first unwatched one.
You can select another episode from the list. The time on the button is
your saved position. If the video is already loaded, the player keeps the
current session and tracks. You can also play from a saved title card in
your library. The card checks for a downloaded copy first.

The line below the button explains the choice. You might see the last
source, a language listed by the provider or an estimated resolution.
Filename hints are estimates. **Choose source** opens the manual list.

The source list names the provider reporting each RD+ hit. **Playback
verified now** applies to the active video. A checked filename means that
Kinora read the torrent file list. The estimated format can still be wrong.
You can choose an available result while other add-ons are searching.

When a manually selected torrent buffers, Kinora shows how many pieces
near the scene are verified. It starts with the saved position and follows
the player's actual requests once it seeks. The wait estimate uses the
missing pieces and current download speed. **Waiting for data** means
there is no measurable speed yet. Select **Choose another source** if the
pieces do not arrive. Ranking never starts a local torrent.

On Android TV, the play button gets focus when a suggestion is ready.
Press **OK** to play or move right and press **OK** to choose a source.
If you have already moved the focus, Kinora leaves it in place.

Under **Settings → Playback → One-tap playback in Streams**, choose a
preference for RD+ or HTTPS, resolution, SDR, HDR, Dolby Vision, sound,
languages and compatibility. **RD+ only** excludes ordinary direct links.
A size limit also excludes files with unknown sizes. Preferences apply
to this profile on this device. The last 16 successful playback formats
can break ties. Turn off **Learn from successful starts** to erase them.

If a link expires, Kinora can try up to two other
sources for the same film or episode. It excludes conflicting cut labels.
When files have no such labels, check the runtime as the cut may vary.
Account, rate limit and network errors stop automatic retries. You can
turn off **Try another matching source**.

Automatic selection never starts local file sharing or adds a transfer to
your RD account. For a reported RD+ magnet, Kinora looks for a ready file
among your 50 most recent transfers and checks up to two more pages of
50 if necessary. Stremio add-ons can supply a playable
RD+ link directly. When no source qualifies, choose one yourself. Select
a torrent manually to start it. **Continue watching** can still reopen a
torrent you played previously.

### Cast to Chromecast (experimental)

In **Streams**, select **Sources → Quality → Chromecast** to see likely
matches based on file type and codec labels. The filter favours older
receivers and hides formats such as 4K and HEVC. Choose **All** to see
every source.

For torrents with no file type listed, choose **Check torrent formats**.
Kinora requests file lists to identify the relevant video. Peers can see
your IP address during this check. Video downloads start when you press Play.

1. Connect your phone or computer and Chromecast to the same local network.
2. Start the movie in Kinora. For Internet Archive titles, choose **BitTorrent**
   or **HTTPS** in **Streams**. Prefer MP4 with H.264 video and AAC audio.
3. Select a track under **Subtitles** and check its timing. You can use
   **Find subtitles…** or open an SRT file.
4. On **Now playing**, choose **Cast to Chromecast**, check the subtitle
   track shown and select your TV. If discovery fails, enter the Chromecast's
   local IPv4 address.

Keep Kinora running. Allow incoming traffic from your TV through the firewall.
Use a trusted network since the TV fetches the movie and selected WebVTT track
over HTTP. Guest networks that isolate devices will prevent this.

Pause, seek and adjust volume in Kinora. **Stop casting** leaves local playback
paused at the TV's position. To switch text tracks or turn subtitles off,
choose **Subtitles**. Kinora reloads the movie on the TV at the current
position. For embedded picture subtitles such as PGS, use **Automatic**
with Kinora Server 3.5 or later. The server burns the selected track into
the video. Keep its delay within ten seconds. Only the primary subtitle
appears on the TV. Select **Audio track** to change languages during
playback. Kinora keeps the current position and preserves a pause.

The standard Google receiver needs no setup. Under
**Settings → Playback → Chromecast**, you can enter the **Kinora Web Receiver app ID**
of a trusted [registered receiver](CAST.md#kinora-web-receiver). It receives
the title, a temporary video link and, when online lookup is enabled, public
artwork if available. On a TV that forwards remote keys, use an arrow key
to open the track controls. Press OK on an intro or credits button to skip.
If the receiver is unavailable or rejects the format, Kinora tries the
standard receiver. Clear the field to always use the standard receiver.

When a streamed episode finishes, autoplay can send the next one to the
same TV. Cancel during the last ten seconds to stop after this episode.
A new episode inherits audio and subtitle languages and timing. A resumed
episode keeps its own saved choices. Kinora also remembers a streamed
film’s audio selection across source changes and downloaded copies.

Kinora uses track tags and names to distinguish dialogue, audio description
and commentary. If the requested audio cannot be matched, playback stays
paused. Choose an available track to continue or select a different source.
On Android, Back dismisses the choice and leaves playback paused. You can
also turn subtitles off. SDH and CC include sounds and speaker names.
**Selected dialogue only** marks tracks covering parts of the dialogue
or translating text on screen.

Use **Automatic** to keep an alternate audio track or an audio offset
when casting. Kinora processes audio as needed and can copy compatible
H.264 video without encoding it again.

Choose **Automatic** when streaming a video with embedded subtitles.
Kinora sends the video and the selected text track in short segments
starting at your playback position. The connection dialog shows the current
step and lets you cancel. If the TV cannot load the video, check whether
your VPN allows local network traffic.

Kinora waits for playback to begin on the TV. If the receiver rejects
the format in **Automatic** mode, Kinora retries with a different format
at up to 720p. If startup fails, the phone stays paused. If the TV skips
the subtitle download, Kinora warns you and keeps the video playing.

On a seekable film with a known duration, **Automatic** can start the
Cast stream at your saved scene. Small seeks within the prepared video
can use the TV's own controls. Use the timeline in Kinora to go back
before the point where you started casting.

If the TV stops advancing for about eight seconds during playback, Kinora
tries to restart at the last confirmed picture. It can reconnect to the
same item if only the control connection was lost. Pausing deliberately
suspends the stall check. An error stays visible if recovery fails.
**Preparing more video…** means the phone needs more playable data.
**Waiting for the TV** shows how much video is ready on the sender.

Opening Cast checks the video, audio and selected subtitles. For local
video conversion, Kinora also checks whether FFmpeg lists an H.264 encoder.
The dialog shows the planned method and which device will do the work.
The player then shows the actual method, including any fallback at startup.

You can change **Cast quality** during playback from this device. The TV
may reload at the current scene. Paused playback stays paused. Kinora
Server adjusts quality automatically. If remote control disconnects,
Kinora tries to rejoin the current video first. If recovery fails, check
that playback has stopped on the TV before choosing **Continue on this
device**. For a stream that needs a fresh link, choose another source at
the saved position.

Kinora remembers working quality choices per TV in your local profile.
Discovered receivers use their Cast ID when available. Manual connections
use the IP address. An explicit quality selection overrides the saved
choice. **Use saved TV choices** applies the stored quality when compatible
with this film. **Reset saved TV choices** clears the profile's choices. This
preference never grants permission to transfer a source to a server.

**Automatic** can send compatible
MP4 or WebM directly without embedded subtitles. When resuming H.264 in
MP4, it can also repackage the video to start near the saved scene. For
other files Kinora can repackage H.264, convert audio to stereo AAC,
or encode video as H.264. Choose **Original quality** to send
the source unchanged. **Convert to 1080p** and **Convert to 720p** force video
conversion up to the chosen resolution. To try HEVC, choose **All** in Sources.

Kinora converts on the phone or computer using FFmpeg. Android needs a
working MediaCodec H.264 encoder, and desktop builds need libx264 for video
conversion. On Android you can turn the display off while casting. Keep the
app running and the device powered during long sessions. A seek outside
the prepared video can take a few seconds while Kinora reloads the TV.

### Keyboard shortcuts

| Key | Action |
| --- | --- |
| Space or K | Play / pause |
| ← / → | Back / forward by the seek step (10 s by default) |
| J / L | Back / forward 60 seconds |
| ↑ / ↓ | Volume up / down |
| M | Mute |
| [ / ] | Slower / faster; Backspace for normal speed |
| , / . | Previous / next frame |
| Page Up / Page Down | Previous / next chapter |
| P / N | Previous (or restart) / next in the queue |
| B | A–B repeat: set A, set B, clear |
| S | Screenshot |
| F | Fullscreen |
| Ctrl+O | Open a file |
| / or Ctrl+K | Search every library |

The full list is under **Settings → Shortcuts**.

## Kinora on Android

The app is Kinora itself, not a remote control: it plays files on the phone,
builds libraries from them, and reaches network shares and Kinora servers. The
pages are the same as on a computer. You’ll find **Streams** in the bottom
bar and **Music** under **More**.

- **Your files:** the first time you choose a file or a folder, Kinora asks for
  access to all files. A library needs it, to find the subtitles and artwork
  beside a film. Shares, servers and files opened from other apps work without
  it.
- **Watching:** a film fills the screen and turns it to the side. Touch the film
  for the controls; touch twice on the left or right side to skip 10 seconds.
- **Mini player** opens when you press **Back** on a phone or tablet.
  Drag it to move it, tap it for full screen or tap the X to stop. Use the
  playback bar to pause and resume.
- **Picture-in-picture** starts automatically when you go Home or switch apps
  while a video is playing on the device, including in the mini player.
  If your device lacks support or picture-in-picture is disabled for Kinora
  in Android settings, the video pauses when the app is hidden. Music, paused
  films and Chromecast playback do not open a picture-in-picture window.
- **Music** goes on with the app away and the screen off. The notification, the
  lock screen and the buttons of a headset control it. It gives way to calls.
- **From other apps:** choose Kinora under *Open with* for a film or a song in a
  file manager.
- **Screenshots** are saved among the phone's pictures, in `Pictures/Kinora`.
- **"Kinora needs a newer Android System WebView":** the part of Android that
  shows the pages is too old. Update *Android System WebView* and *Chrome* in
  the Play Store, then open Kinora again.

Shortcuts, the choice of video window and *always on top* are for computers
only, and there is no picture in picture. ffmpeg on the phone cannot read AV1,
so such films play but get no thumbnail.

### On a TV

On Android TV and Google TV the same app is used with the remote control.

- **Installing:** put the file that ends in `arm64.apk` on the TV, for example
  with a USB stick, and open it with a file manager there. If Android says that
  the app does not work on the TV, take the one that ends in `arm32.apk`: many
  TVs and boxes run a 32-bit Android.
- **Moving about:** the arrows move the orange frame, OK chooses, and Back goes
  back. Left from the page leads to the menu.
- **Search in Streams** using the box above the tabs or the one inside a tab.
  Use the arrows to move past a search box. Press **OK** to type and
  **Back** to close the keyboard and keep your search.
- **Watching:** left and right skip 10 seconds, OK pauses, and up or down leads
  to the buttons, such as subtitles. The remote's own play, pause, forward and
  rewind buttons work too.
- **Your files:** when Kinora asks for access to all files, Android may show a
  list of apps: turn on the switch for Kinora, then press Back.

#### Remote and home screen in the development build

Go left from a poster to open the sidebar. Right or Back closes it and
returns to your previous selection. Choose **Voice search** in the sidebar
or use the search key if Android passes it to Kinora. The system speech
service handles the microphone and may use a network connection. Kinora
receives the search text. You can also move past search fields with the
arrows and press OK when you want to type.

In **Settings → Interface** choose your poster size and optionally enable
two features that start off.

- **Preview on focus** shows details when you pause on a poster. Local
  movies and episodes can show a silent three-second preview when thumbnail
  generation is enabled. Streams can display artwork without starting a stream.
- **Watch Next on the TV home screen** makes titles and progress from the
  active profile visible to anyone using the TV. Kinora offers up to twelve
  movies or episodes in progress and next episodes of series. Select a card
  to continue in the matching profile. Turning the option off removes
  Kinora's cards. The launcher decides which cards appear. Google TV may
  require approval from Google.

#### Use your phone as a remote

1. Connect the TV and phone to the same trusted home network. The TV can
   use Ethernet. Guest networks that isolate devices will prevent pairing.
2. On the TV choose **Settings → Interface → Pair phone**. Scan the QR code
   with the phone's camera within two minutes. Open the link in a browser
   and keep the tab open. You can use this without a server account.
3. Compare the six digits on the TV and phone. Use the TV remote to select
   **Codes match** within one minute only if the numbers match. Otherwise
   choose Cancel.
4. Use the arrows, OK and Back on the phone. The media controls play,
   pause, stop or skip ten seconds in Kinora. Tap **Disconnect** on the
   phone or **Disconnect phone** in the TV sidebar or settings.

The QR code is single-use and pairs one phone. Commands use unencrypted
local HTTP. Only use this on networks where you trust the other participants.
The person using the phone can navigate Kinora on the TV. Pairing ends on
a network or profile change, when Kinora leaves the foreground on the TV,
after 20 minutes without a key press, or after four hours at most. Scan
a new code if you reload the browser page.

#### Adjust picture and sound

In **Settings → Playback → TV output** you can disable any of the automatic
options. These settings apply to playback in Kinora on the TV. A Cast
receiver manages its own picture and sound.

- From Android 11 Kinora can request a seamless change to the film's frame
  rate. Android decides whether to switch and Kinora releases the request
  when paused.
- HDR10 and HLG require matching content, display support and a ten-bit
  video surface. The player otherwise tone maps to SDR. Restart Kinora if
  you enable HDR during playback.
- Kinora sends decoded PCM up to 7.1 channels where the output reports
  support. It uses stereo when unsure. Switch off surround if a particular
  TV or receiver has trouble with that mix.

## Building a library

1. **Settings → Libraries → Add a library.** Choose a type: movies, TV shows,
   anime, music, home videos or other. Then add one or more folders.
2. Kinora scans the folders. It reads each file's details with ffprobe, works
   out titles, years, seasons and episodes (or artists, albums and tracks),
   and makes thumbnails. Your files are never changed.
3. New and changed files are picked up automatically while Kinora runs. That
   is the *watch folders* setting under Settings → Libraries. You can also
   press **Scan** on a library page, or turn on a scan at every start.

Name files the usual way: `Film Title (2019).mkv`, `Show/Season 01/Show
S01E02.mkv`, `Artist/Album/01 Track.flac`. Artwork beside the files is used
before anything downloaded, for example `poster.jpg`, `folder.jpg`,
`cover.jpg`, `fanart.jpg`, `<file>-poster.jpg` or `season01-poster.jpg`. So
are Kodi `.nfo` files (`movie.nfo`, `tvshow.nfo`, `album.nfo` and the like).
An image must be a real JPEG, PNG or WebP file of at most 32 MiB; an empty
file, a text file or a folder with an image's name is ignored, and so is one
of the files past the first 5 000 in a folder.
A year in a title is kept as part of it: `2001 A Space Odyssey (1968)` is the 1968
film, and `1917` or `2012` is a title, not a year. A part before the year is
part of the title too: `Dune Part Two (2024)` is a film of its own, while
`Film (2000) part1` and `part2` are one film in two files.

Links inside a library folder are followed only when they point inside that
same folder, and each file or folder is used once. A link that points outside
the folder, loops back on itself, is broken, or leads more than 64 folders
deep is skipped: the scan does not read it, and the last scan's **details**
lists its path and the reason. A link to a file inside the folder is the same
item as the file itself, not a second copy.

### Metadata and artwork

After each scan Kinora looks items up online. It only accepts a match it is
confident about.

- **TV shows** come from TVmaze and **music** from MusicBrainz. Neither needs
  an account.
- **Films** need a free TMDB API key, entered under **Settings → Metadata**.
  Without one, films keep the names from their files, unless a metadata
  plugin finds them (see Plugins below).
- You can turn online lookups off entirely in the same place.

An answer Kinora cannot read, an error from the service, or a service that is
too slow to answer all say nothing about the item: it stays "not matched" and
the next scan (or **Refresh metadata**) tries it again, while the other items
are matched in the same run. Kinora waits and asks again (up to twice) when a
service answers "too many requests" or fails, and pauses requests to that one
service meanwhile. A match you picked is never replaced. A service never stores
more than 100 credits or 20 genres for one item, and cuts a title, description
or name at 4 096 characters.

If a match is wrong, open the item and use:

- **Fix match**: search and pick the right entry. Your choice is kept, also
  when you refresh.
- **Refresh metadata**: fetch the details again.
- **Edit details**: change a title, year, description and so on. Fields you
  edit are locked, so lookups never overwrite them.
- **Choose artwork**: pick another poster or backdrop, or an image file.
  Reset goes back to the automatic one.
- **Merge a duplicate into this**, **Split into its own item**, and moving an
  episode, for items Kinora grouped wrongly. Corrections survive rescans.

### Browsing

Library pages have:

- sorting by title, date added, year, rating or last played;
- filters for unwatched, favourites, 4K and genre;
- a search box.

Large libraries load as you scroll. The count at the top is always the full
number. The search box in the sidebar (**/** or **Ctrl+K**) searches every
library at once. It shows the best 24 films, shows, episodes and so on and
says how many match in all; **Show more** adds the next 24 of a group. The
search box on a library page lists every match. Search ignores case and
accents, also for letters such as `ø`, `æ`, `ß`
and `ł` that are letters of their own: `soren` finds *Søren*, `strasse` finds
*Straße* and `lodz` finds *Łódź*.

The top search box also searches **Streams** when an add-on is connected.
The add-on receives your query. Open Streams searches Cinemeta and can add
results from the Internet Archive. Movies and TV shows appear in separate
groups. Select a poster to choose an episode or source. To search just one
library, use the search box on its page.

Item pages show the cast and crew; a name leads to everything that person is
in. An item with several files (a 4K and a 1080p copy, for example) lists
each version, and you can choose which one plays.

![A movie library: search, sort, genre and filter controls above a grid of films](images/movies.webp)

![A film's page: details, actions, cast and crew, and the file with its streams](images/film.webp)

### Series and downloads in development builds

Choose **Follow show** in **TV Shows**, **Streams** or a server library.
Open **Episode calendar** from Home or TV Shows. Turn on the bell to
receive in-app alerts when new episodes arrive. Kinora saves them for
this profile on this device. Dates come from the catalogue. An episode
may take longer to get a playable source.

While the app is visible it checks local shows after a scan and once an
hour. With online lookups enabled, it checks server shows hourly and
streaming catalogues every six hours. It also checks for overdue updates
when you return. Select **Refresh shows** to check again. Saved dates
remain available offline.

During the last ten seconds, select the countdown to cancel the next
episode. The rest of the queue stays intact.

Use **Play next episode** on a series card. Streams gives unfinished playback
priority and opens a downloaded episode directly when available. You can
continue on the current Cast receiver. On the episode list, use the check
button or mark the selected season watched or unwatched. Marking an episode
watched clears its resume point. Search and library cards offer **Open local
copy** for a unique match by title, media type and year.

Under **Source order**, choose **Fast start** for cached and direct sources,
**Original quality** for remuxes and higher resolutions, or **Save battery**
for likely direct playback. These are estimates. Check the reasons below
the top suggestion. Files labelled as a different episode are excluded, and
audio language takes priority over resolution.

Android preloads on Wi-Fi by default. In **Settings → Playback**, allow source
lookups on mobile data or also prepare the end of a torrent file where the
seek index often lives. The 2 or 8 MiB target applies per attempt. Metadata
and transfers in flight can use extra data. Switching shows cancels preloading.

Expand **Download after this episode** to choose 1–3 episodes, audio and
subtitles. Press **Queue next episodes** on an HTTPS or BitTorrent source.
The queue skips watched episodes and existing copies and uses durable
links only. The entire file is saved. Language choices apply when present.
**Downloads** shows free space. Interrupted jobs with reusable sources
resume after restart. Manually paused jobs stay paused.

### Travel mode

1. In **Streams**, open the episode to start from. Choose 1–3 episodes,
   audio and subtitles, then **Keep the next 3 episodes available** beside
   an eligible source. The button reflects the selected count.
2. Open **Downloads → Travel mode** to check languages and estimated size
   or adjust the storage limit (initially 10 GiB). On Android you can require
   charging for travel copies and Wi-Fi for all downloads.
3. Select **Check before travelling**. Kinora opens each completed video
   locally and checks the first frame and selected tracks. Download damaged
   travel copies again. Choose another version for missing languages.
   Check again after changes. Start offline playback from **Downloads**.

The queue refills while Kinora is open. It skips watched episodes and counts
existing copies. It uses durable HTTPS or BitTorrent sources from Open Streams,
keeping the selected transport. RD+, private add-on links and temporary links
are excluded. Storage checks may block automatic transfers of unknown size.

**Stop refilling** leaves existing downloads alone. **Remove finished travel
episodes** applies only to automatic copies when offline playback reaches
the end. Manual downloads and history stay intact. If sync is enabled,
the profile exchanges changes when reconnected. You can resolve conflicting
positions from simultaneous viewing.

### Find something to watch

Open **Find something to watch** from Home, search results or Streams. Try a
series name. On Android TV, press OK in the search field to open the keyboard.
Combine **Swedish audio**, **Swedish subtitles**, **Under 45 minutes**,
**Available offline** and **Works on my TV**. Choose **Save filter** to reuse
the combination in this profile.

Each version must qualify independently. Check **Missing information** for
uncertain results. Streams relies on provider metadata. Open an episode in
Streams to refresh its sources. Run the travel check for track information
on downloads. The TV filter estimates compatibility from Android TV decoders,
display capabilities and file metadata. Open a card and choose a version
and source. Servers use their preferred version. Streams fetches fresh links.

With thumbnails enabled, seeking with the remote or hovering over the timeline
can show a preview. The time stays visible if no image is available.
Use Back to return to the same card with the filters intact.

## Collections, playlists and the queue

- **Collections** are hand-picked, or *smart* collections defined by rules
  (kind, genre, years, unwatched, favourites, 4K). Film series from TMDB or
  NFO movie sets appear by themselves. A smart collection or playlist shows
  and plays at most 1000 items; its page says so when more match. When rules
  cannot be meant (no rule at all, a first year after the last, a limit above
  1000), the dialog says what is wrong and nothing is saved.
- **Playlists** can mix library items with loose files and stream addresses.
  They can also be smart, and you can import and export them as M3U/M3U8.
  An exported playlist can be imported again on the same computer, also with
  files on a network share as long as they are still in your library.
- **The queue:** playing an episode queues the rest of the show, and playing
  a track queues the rest of the album. Use *Play next* and *Add to queue* to
  change it, reorder or shuffle it, or repeat one item or the whole queue.

## Network shares

On the **Network** page, add a saved location. It can be an SMB share (from a
NAS, Windows or Samba) or a WebDAV folder (Nextcloud or another web folder).

- **Test connection** checks the details before you save them.
- Passwords are kept in the system keychain, never in Kinora's database.
- You can browse and play files without mounting the share.
- **Add to library** makes a folder on a share part of a library. It is
  rescanned on a schedule (hourly by default, Settings → Libraries), because
  shares do not report changes.

Media servers on your network that speak DLNA/UPnP are listed there as well.
You can browse and play them, but not add them to a library.

Tested with Samba 4, WsgiDAV and minidlna on Linux; not yet with a Windows
or NAS share. WebDAV supports only basic authentication, so use `https://`
outside a trusted home network.

## Kinora on other devices: the media server

`kinora-server` serves your library to other computers. It is managed from
the command line on the computer that holds the library:

```bash
kinora-server add-user Ada --admin    # asks for a password (8+ characters)
kinora-server                          # serves http://127.0.0.1:8686
```

On another computer, open Kinora and choose **Network → Kinora servers → Add
server**. Enter the server's address and the account. From there you can:

- browse the server's libraries and play from it, either directly or at a
  lower quality for slow connections;
- download copies for offline viewing (**Downloads**). Progress goes back to
  the server.

The server listens only on the computer it runs on until you start it with
`--allow-lan --bind 0.0.0.0:8686`. It refuses to do that until an
administrator with a password exists. It does not use HTTPS: keep it on
your home network and never forward its port to the internet. The last
administrator cannot be deleted, so the server always has someone who can
manage it. Other commands: `set-password`, `delete-user`, `list-users`.
The routes it answers are documented in [SERVER_API.md](SERVER_API.md), for
scripts and other clients.

The server can also run on its own, for instance on a **Raspberry Pi** with
a USB disk or a mounted NAS share: it then manages and scans its libraries
itself (`add-library`, `scan`, `serve --scan-every 60`), looks up titles,
descriptions and artwork online (`match`, `serve --scan-every 60 --match`;
shows through TVmaze, films only with your own TMDB key) and runs as a
service. `--hw-encoder auto` lets a server encode with the graphics hardware
where it works (it falls back to the processor otherwise). [RASPBERRY_PI.md](RASPBERRY_PI.md) walks through it.

### Compare watch history with Trakt or AniList (v3.9)

Open **Settings → Streams → Watch history** in the app. Each connection is
optional and needs your account and a personal client ID. Never enter
a client secret.

- **Trakt**. [Register your client](https://app.trakt.tv/settings/apps)
  with redirect URI `urn:ietf:wg:oauth:2.0:oob`. Enter the client ID and
  request a code. Enter it at [Trakt](https://auth.trakt.tv/activate).
  Keep the dialog open until your account name appears.
- **AniList**. [Register a client](https://anilist.co/settings/developer)
  with redirect URL `https://anilist.co/api/v2/oauth/pin`. Enter the client
  ID, choose **Get AniList token**, approve and paste the token into Kinora.

Pick a library or Streams movie or season. Trakt looks up its IMDb ID.
For AniList enter the link or ID for that exact season and verify that
episode 1 matches. Select **Compare history** and check both titles and
the episode numbers. Choose which account to update. Each preview is
valid once for three minutes. Compare again after an interrupted request.

Kinora adds watched items and leaves resume points alone. Exports include
watch dates for Trakt and a consecutive episode count and status for
AniList. Kinora skips specials and multi-episode files and never fills in
gaps. It does not report playback automatically. Each profile saves its
credentials in the device keychain. **Disconnect** removes them locally.
To revoke access at the provider, visit its connected application settings.

### Profiles and devices in development builds

Use **Settings → Interface → Local profile** to create or switch profiles.
Kinora restarts on a switch. Your existing library stays in the main profile.
Each profile keeps its own home rows and order, settings, downloads and history.

**Recommended for you** uses local history and favourites, matching
genres, credits, years and titles. Kinora can reuse public metadata from
Open Streams without sending a viewing list to the catalogue. It keeps
up to 320 public titles for up to 30 days. Hiding this row clears that cache.

Use **Profile PIN → Set PIN** to require 4–8 digits at startup. Choose
**Lock and restart** before passing the device to someone else. The viewer
can select another existing profile or use a TV remote to enter the PIN.
Changing or removing it requires the current PIN. Five failed attempts
trigger a 30-second delay. Eight trigger a five-minute delay.

This is a local screen lock. Anyone with filesystem access can read local
files. Watch Next on Android TV can expose titles outside Kinora if you
enable it. Library backups and profile sync omit the PIN.

1. On a signed-in device, open **Network**, select the key beside your Kinora
   server and choose **Pair a device**. Leave the dialog open.
2. On the other device choose **Add a Kinora server**, enter the same trusted
   address and select **Use pairing code**. Read a QR image or enter the
   single-use code within two minutes. It signs you into the same account.
   Prefer HTTPS.
3. In **Devices and sync**, revoke other sessions or enable **Sync Streams
   progress** on both devices. These features require an updated server.

### Continue on another screen

Streams sync is off by default. Each profile can select one account. Update
both apps and the server, then enable sync on both devices as described above.

**Direct transfer in 4.1.4** requires two updated apps and the same account
on an updated Kinora Server. Server library titles work with Streams sync off.

1. Open Kinora in the foreground on the receiving device. Unlock the intended
   profile and stop any playback. Under **Devices and sync → This screen**,
   choose a label such as **Living room TV** or **My phone**. You can also
   disable incoming transfers here.
2. Choose **Continue on another screen** in the player and select a device.
   If the list is empty, wait a few seconds and choose **Refresh**.
3. Check the account, title and episode on the receiving device. Choose
   **Continue here** or **Decline**. The receiver prepares its own source
   while paused. Once the picture and tracks are ready the first device
   pauses and sends the final position. A paused film stays paused.

The server relays a device label, title ID, episode, edition markers, timing,
pause state, track preferences and offsets. Private playback links and
credentials stay on each device. If the edition or tracks are unavailable,
you can continue on the first device. If contact is lost during the final
confirmation, check the other screen before pressing Play again.

Choose **Send position only** for a manual switch. Casting and older servers
use this option directly. Open the same title on the second device and pick
a source if needed. Use **Devices and sync → Sync now** to refresh manually.
If both sides changed since the last exchange, choose **This device** or
**Server** to keep one position. Dismiss the dialog to decide later.

Kinora compares up to 150 recent supported movies and episodes when the app
regains focus, when connectivity returns and about once a minute. Starting
with 4.0, the server also notifies other connected devices on the same
account when progress changes. Pause before turning off the TV and wait
for your phone to show the same position so the last second is saved. Regular progress sync
exchanges catalogue identifiers, timing and completion. Playback URLs
and provider credentials remain local. Items opened from a server library
save their position to that account independently of Streams sync.

To leave a server-hosted TV session and continue on your computer, open the
TV remote, pause and wait for the displayed time to match the TV. Stop
casting and open the same episode on your computer using the same server
account. Choose the same cut when switching sources. For Streams, enable
queue and language sync on both devices to carry your track preferences
across. The replacement file needs to include matching tracks.

### Watch in a browser and invite others

Open [Kinora Server](LINUX_SERVER.md) over HTTPS. Sign in, allow first-party
cookies and select **Library**. Search, resume and choose your tracks.
**Original** requires a file your browser supports. Choose **Server · adaptive**
to convert video as you watch. Selecting a specific audio track or a picture
subtitle also uses conversion.

1. Start a movie or episode and choose **Watch together**. Share the code
   privately with your guests.
2. Guests sign in on the same server and choose **Library → Join a room**.
   Enter the code, then choose **Start playback** if prompted.
3. The host can play, pause, seek and adjust speed. Each viewer chooses
   their own audio, subtitles and quality. Use separate accounts to keep
   separate viewing histories.
4. Choose **Leave room** to continue on your own. **End room** pauses the
   guests when the host closes the room.

Up to eight people including the host can watch for up to eight hours.
If the host disconnects, guests wait after six seconds and the room closes
after 90 seconds of inactivity.

### Queue and version choices

Use **Add to profile queue** on a movie or selected episode in Streams.
On Home, move an entry up or down or remove it. **Next from Streams** uses
the episode guide and watched status. **Choose version** lists available
library cuts, downloads and saved sources for that episode. Kinora checks
the IMDb ID or an unambiguous title and year, plus season and episode.
It asks you to review resume timing when the duration changes significantly.

To share more than recent positions, enable **Sync Streams progress** in
**Devices and sync** and then **Sync queue, languages and subtitle preferences**
for the same account on each device. This shares the queue, episode guides,
language order, audio roles and forced or SDH text preferences. Devices
still resolve their own files and providers. If two offline devices edited
the same position, choose the time to keep when they reconnect. Explicit
watched and unwatched changes take priority over older progress reports.

### Cast from the home server

Play a file from your paired server, open **Cast to Chromecast**, select
**Automatic** and choose that server under **Play from**. Even with a
resolution limit on the phone, the server can reopen the original file at
your position. Use **Original quality** on the phone to pick an embedded
subtitle or alternate audio track before casting. **This device** keeps
control on the phone for compatible sources. The TV needs a direct network
route to the server and the server needs FFmpeg.

In **Automatic** mode the server can send the original video for H.264
up to 1080p or HEVC up to 2160p. If the TV rejects the video or stalls,
the server tries encoding H.264 at the last confirmed position. This
requires a working encoder on the server.

Wait for **TV remote**. You can now close Kinora. Open Kinora on any
paired device signed in to the same account and select **TV remote** to
pause, seek or stop. Closing the controls leaves the TV playing. The server
saves progress and continues through queued files from its own library.
Selected text subtitles, including external WebVTT cues, and audio delays
up to ten seconds are supported. From server 3.6 you can switch audio and
subtitles, including burned-in picture tracks, in the remote. When preloading
is enabled, the server reads up to 2 MiB of the next queued library file
during the final minute.

### RD+ and public torrents through the home server

Pair a trusted server under **Network**. Choose **Automatic** and select it
under **Play from** for a supported source. The server plays the selected
stream. Further episodes that require provider access need the phone.

**RD+** requires an identifiable direct Real-Debrid media link, including
links from compatible cached Stremio sources. Pair over HTTPS through
[a trusted local proxy](LINUX_SERVER.md#rd-over-https). Keep the same public
IP address on both devices. Only the temporary link goes to the server.
If it expires, choose a new source in **TV remote** to resume a supported
catalogue title. The API key remains on the phone.

For public torrents, start the server with `--allow-torrent-cast`.
Peers can see the server's IP.

**BitTorrent** requires a public torrent with available peers. The sender
shares the file index, info hash and public torrent file metadata. The
server discovers peers via DHT and stores pieces temporarily. Private
torrents or sources requiring specific trackers still need the sender.
An RD+ failure never switches the session to BitTorrent.

### Wi-Fi downloads

On Android, enable **Download on Wi-Fi only** under **Downloads**. Transfers
queue when Wi-Fi disconnects and resume when it returns while Kinora is open.
After restarting Kinora you may need to resume a paused transfer manually.

## Plugins

Plugins add features without changing Kinora itself. Today they can be
*metadata plugins*: they find titles, years, descriptions, genres and posters
from sources Kinora does not know. Their results are offered in **Fix
match**, and they are asked during automatic matching when Kinora's own
sources find nothing. *Subtitle plugins* find subtitles for what is
playing: choose **Find subtitles…** in the player's subtitle menu, check the
title, and load one of the results. A subtitle you load is remembered and
loaded again the next time that file plays. *Item action plugins* add
actions to the **Plugin actions** menu on a title's page. An action can show
you a message or suggest a web page: Kinora shows the address first and
opens it in your browser only if you choose **Open link**.

Use **Source order** to put reported RD+ hits, likely Chromecast matches,
direct links or smaller files first. The choice stays on this device.
The quality filters still work, and a matching saved source takes priority
on resume. A cache report can become stale.

**Open Streams** comes with Kinora. Open **Streams** and choose **Install**.
It runs inside the app, without a server,
a computer or a terminal. It sends requests to the Internet Archive, torrent
sites and the pages you add, and with BitTorrent others who share the same file
can see your IP address. When a torrent holds several films, only the one you
choose is downloaded.

In **Streams**, use the search box above the tabs to search movies and TV
shows together. Results appear in two groups. Select a tab to search just
movies or just shows with its own search box. Clear the combined search
with the cross to return to the last search in that tab.

Autoplay tries to keep the audio language you were listening to, including
when casting. Kinora uses filenames as clues and checks the actual audio
tracks before playback. If every track has a language label and none match,
Kinora tries another source when possible. If the last file also lacks the
language, it stays paused. Press Play to use the available audio or choose
another source.

**Preload the next episode** is on by default under **Settings → Playback**
when autoplay is enabled. During the last 90 seconds (at most the last fifth
of an episode), Kinora looks for a similar source. During local BitTorrent
playback it can also fetch the beginning of the next video and index data
near the end. This uses extra data and peers can see your IP address.
Pausing, buffering or seeking back outside that window cancels preloading.
Kinora waits for sufficient buffer before fetching video. In the last five
seconds it can open a direct HTTPS file or an available RD+ file. On Android
this requires Wi-Fi even if you allow some mobile data for torrents.
It never adds a new RD transfer during preparation. Turn the setting off
to wait until the episode ends.

Open **Settings → Streams → Stremio add-ons**. To use
Torrentio, connect Real-Debrid and choose **Enable Torrentio with Real-Debrid**.
This sends your personal Real-Debrid API token to torrentio.strem.fun in
the request URL. Only enable it if you trust the service. No separate DMM
key or StremThru setup is needed. Remove it with the trash button.

For another stream provider, paste its configured HTTPS or Stremio manifest
link and choose **Install add-on**. Kinora keeps the link in the device
keychain. Opening a title or preparing the next episode sends the IMDb ID
and episode numbers to compatible installed providers. These providers add
sources to the current catalogue. Supported streams include HTTPS video files
and BitTorrent info hashes. Custom request headers and playlists are unsupported.

Results appear as providers respond. **RD+ · Reported** is the provider's
availability claim. **RD+ · Verified** identifies the active source in the
player. If a link expires, Kinora can request a new link for the same file.
A different file length or header stops the retry. An RD failure never
starts a local torrent automatically.

If opening takes a while or video buffers in the Android full-screen player,
**Choose another source** appears after three seconds. Choose a file for
the same episode. Review the position if the player detects a different cut.

Torrentio results marked **RD+** appear first under **Sources**. Choose **RD+**
to filter by cache reports and optionally select a resolution. The provider
resolves the selected file on playback. Its report may be stale. Kinora
will not start a local torrent when you play a Torrentio RD+ result.

Connect your account in **Settings → Streams → Real-Debrid**
and choose **Enable RD+**. Enter a Debrid Media Manager sponsor API key to
send torrent hashes and that key to DMM. Leaving the field empty sends the
hashes and your personal Real-Debrid token to **stremthru.13377001.xyz**.
Save an empty field to switch from DMM to StremThru. Keys are stored in the
device keychain. **Disable RD+** removes the setting and any DMM key.

Choose **RD+** under **Sources → Quality**. You can combine it with a resolution.
For DMM and StremThru the badge applies to a whole torrent. A report can be stale or omit your
episode. Unmarked sources may still work. Checking leaves your account unchanged.
**Play via Real-Debrid** checks up to 150 recent transfers and inspects
at most four matching transfers in detail. It reuses the requested file
when it has its own link. A manual selection can add a magnet if the search
completes without a match. Access errors and rate limits stop the attempt.
Changing titles cancels the lookup. Real-Debrid autoplay
prioritizes reported hits among equally good audio language matches and
tries at most one magnet per episode.

To install another plugin, open **Plugins → Install plugin…** and choose its
folder. The dialog shows what the plugin is and which web addresses it wants
to contact.

- **Nothing is allowed until you tick it.**
- A plugin cannot read or write your files at all.
- It can only contact the hosts you allowed.
- Every call it makes has time, memory and request limits.

You can turn a plugin off or remove it on the same page.

## Settings

Open **Settings** at the bottom of the sidebar.

### Interface

Choose and reorder rows under **Home sections**. **Featured** offers a
playable title from visible rows. Local titles and downloaded episodes
remain playable offline. **New from followed shows** starts with the
first unwatched episode even when a new season arrives. Hiding a row
keeps your history and saved items. Enable **Hide spoilers** to hide
pictures and plot summaries of episodes you haven't finished.

- **Language:** English or Swedish (svenska). The whole interface changes
  at once; titles and descriptions of your media stay as they are.
- **Theme:** dark, light, or following the system.
- **Poster size.**
- **Reduce motion:** turns animations off. Kinora also follows the system's
  reduced-motion setting.

### Playback

**Skip intros automatically** skips a marked intro once per play. It is
off by default. Credits and estimated jumps always require a press.

- **Hardware decoding:** automatic by default; turn it off if a film shows
  the wrong colours or stutters.
- **Video display:** the player's own window, or embedded on the **Now playing**
  page (experimental).
- **Volume**, **Seek step** (for the arrow keys) and **Preferred audio
  languages**.
- **Resume after** and **Mark watched at:** how much of a file must have
  played, in per cent.

### Subtitles

- Under **Preferred languages**, select **Add language…** to pick one or more
  languages. Use the arrow to move a language up or the cross to remove it.
  Automatic selection tries the languages in order.
- Change font, scale, colours, background opacity and position while watching.
  Some styled tracks define their own appearance. Use **Second subtitle** in
  the player to show another language. Kinora places it on the opposite edge
  when supported. Older mpv versions choose the position themselves. A series
  remembers your language choices within the current profile. A saved
  episode can retain its original primary choice.
- Under **Online subtitles**, select which enabled plugins to search. On
  **Find subtitles…**, the chosen plugins can receive the title, episode,
  release name and preferred languages. Results arrive independently.
  A check mark indicates a matching file name. Choose **Load as second
  subtitle** to keep the current track visible.
- In the subtitle menu, open **Subtitle timing and translation**. Choose
  **Match to audio** during dialogue, review the suggested delay, then
  choose **Apply delay**. This compares up to 100 seconds on your device.
  Manual adjustments also work on picture subtitles. A constant delay
  cannot correct drift between two different cuts.
- Machine translation is optional. Set the address of a trusted LibreTranslate
  service that accepts batches without an API key. Use HTTPS or HTTP on
  localhost. Choose **Send text and translate** to send the selected track's
  plain text for translation to Swedish. Reading an embedded track can
  download an entire stream. A separate subtitle file avoids that cost.
  The translated WebVTT is saved for this profile. Clear the address to
  disable translation. Cancel stops further batches.
- **Listening mode** in the audio menu offers **Clear dialogue** and
  **Night mode** on supported local outputs. Choose **Original sound**
  to disable processing.

### Streams

Open **Real-Debrid** to connect or disconnect your account, browse your
torrents and configure RD+. Open **Stremio add-ons** to enable Torrentio,
install an add-on from a manifest link or remove one. Return to **Streams**
in the main navigation to see sources for a film or episode.

### Pages you add

Connect to Open Streams under **Streams**, then open **Settings → Pages you add**.
Use **Add page** to enter a name and address. Test the page and save it.
You can also edit or delete saved pages here. Select a saved page by name in
**Streams** to browse its films.

### Libraries

- **Watch folders**, **Scan at start-up**, **Generate thumbnails** and
  **Rescan network folders**.
- Add a library, add or remove its folders, scan it, or remove it. Removing a
  library never touches your files. It also removes the resume points and
  favourites of what was in it; your watch history is kept.

### Metadata

- **Look up metadata online:** off keeps Kinora completely offline.
- **Language** of titles and descriptions, such as `en-US` or `sv-SE`.
- **TMDB API key**, needed for films (see
  [Metadata and artwork](#metadata-and-artwork)).

### Shortcuts

Every key Kinora reacts to. The keys cannot be changed yet.

### Data & backup

Where your data is, backups and the export of your watch history: see
[Your data](#your-data).

### About

Turn on **Measure stream and Cast startup** for local timing checks. Open
a source or start casting, then return to this page to see how long it took
for the player or TV to accept the request. Buffering can continue afterward.
Only the last 20 successful measurements are held in memory. Turning the
option off or closing the app clears them.

Open **What’s happening with playback?** using the pulse icon in the
player or Cast controls. Buffering advice is available even with timing
turned off. Kinora shows a general message when there is too little
information to identify which step is waiting.

With measurement enabled, the most recent attempt has a timeline of up
to 32 events. For video in the app, timing starts at **Play** and ends
at the first decoded frame. Automatic source selection includes provider
lookup. Selecting a Cast receiver starts a new timeline. Connecting and
preparing video may overlap. The TV reports position changes, so the first
reported progress can differ from the first visible frame. For server-owned
Cast, Kinora Server 4.1 can also report a busy encoder and the time it took
to encode the first video segment.

Choose **Review anonymous diagnostics…** in **Settings → About**. Reopen
the preview to include subsequent events. **Copy anonymous timings** copies
the timeline, timings, failure counts and delivery methods to the clipboard. **Save
anonymous diagnostics…** writes a new JSON file with these measurements,
the app version, operating system and CPU architecture. Choose an unused
filename. Neither report includes titles, file paths, URLs, keys, raw
errors or device names. Nothing is sent to Kinora.

The version, the licence and where the metadata comes from.

## Your data

Everything Kinora knows is in one folder, which you can move with the
`KINORA_DATA_DIR` environment variable:

| System | Default folder |
| --- | --- |
| Linux | `~/.local/share/kinora` |
| Linux (Flatpak) | `~/.var/app/io.github.felixarvid2.Kinora/data/kinora` |
| macOS | `~/Library/Application Support/app.Kinora.Kinora` |
| Windows | `%APPDATA%\Kinora\Kinora\data` |

The `cache` folder can be deleted at any time; it is rebuilt.

Under **Settings → Data & backup** you can:

- **Back up** the library database and check that a backup is intact.
- **Restore** a backup. It is checked first and applied the next time Kinora
  starts. The library it replaces is kept in the `backups` folder.
- **Export** your watch history as CSV or JSON. The CSV has one row per
  session with the columns `started`, `ended`, `title`, `location`,
  `position_seconds`, `duration_seconds` and `completed`: times in UTC,
  seconds with one decimal and empty when unknown, and `completed` as
  `true` or `false`. A comma, quote or line break in a title or a path
  stays in its cell. A value a spreadsheet would run as a formula (one
  starting with `=`, `+`, `-` or `@`, also after spaces, or starting with a
  tab or a line break) is written with a leading `'`, so the sheet shows it
  as text; that apostrophe is part of the cell. The JSON file holds the same
  rows and any JSON reader can read it.

## When something goes wrong

- **Logs** are written to the `logs` folder, one file per day. Start Kinora
  with `RUST_LOG=info,kinora=debug` for more detail.
- **A film keeps its file name:** add a TMDB key (Settings → Metadata), use
  Fix match, or check that online lookups are on.
- **Items on a network share show as missing:** the share was offline at
  the last rescan. They stay in the library and come back at the next rescan
  once the share is reachable. Test connection on the Network page shows why
  it cannot be reached.
- **Kinora takes half a minute to open (Linux):** on a window manager
  without a desktop portal backend (i3, sway and the like),
  `xdg-desktop-portal` can be started but never answers, and GTK waits for
  it at start, as it does for every GTK application. Install a backend
  (`xdg-desktop-portal-gtk`, or `-wlr` for sway) or remove
  `xdg-desktop-portal`.
