# Checking Chromecast playback

A title on the TV confirms that the receiver got metadata. To confirm
playback we require an advancing PLAYING clock for the same Cast media
session. For sender delivery we also require a video GET. Only the server
can observe that GET during direct server delivery. An intentional paused
load can stay paused. The phone stays paused on failure.

## Playback recovery in 4.1.1

The sender previews delivery from the current stream metadata before
pausing local playback. The actual route can differ if the receiver rejects
the first format. Only an accepted sender session records a TV preference.
Discovery uses the Cast video capability when advertised. The mDNS ID is
a preference hint, never a credential.

A lost control channel first triggers a status request for the same
content. Up to three successful reconnects are allowed per minute, with
an eight-second budget per reconnect. A matching media error or a frozen
clock can trigger a reload at the last confirmed picture. The same
session cannot repeatedly reload without 60 seconds of progress. A missing
pause acknowledgement during a track or quality switch requires confirmation
of the same paused media before proceeding. The local player remains paused.

See the [4.1.1 automated checks and optional TV checks](V4_1_1_VALIDATION.sv.md).

## Kinora Web Receiver

The [optional receiver](../cast-receiver/) uses the [Cast Application
Framework](https://developers.google.com/cast/docs/web_receiver/core_features)
and its [per-load playback settings](https://developers.google.com/cast/docs/reference/web_receiver/cast.framework.PlaybackConfig).
It requires a public HTTPS origin and a [Custom Receiver registration](https://developers.google.com/cast/docs/registration).
The normal Google Default Media Receiver remains the default.

1. Run `node website/build.mjs` from the repository root. The Pages build
   includes `website/dist/cast/`. After that build has been deployed, check
   `https://felixarvid2.github.io/Kinora/cast/index.html` on the intended
   host. You can also serve the four files in `cast-receiver/` from an
   HTTPS origin you control. Keep the relative paths and use Google's
   hosted SDK. A plain browser cannot act as a Cast device.
2. In Google Cast SDK Developer Console create a Custom Receiver with
   that HTTPS URL. Register any development devices while the app is
   unpublished. Google supplies an eight-digit hexadecimal application ID.
   Publishing this registration is separate from releasing the Kinora app.
3. Enter the ID under **Settings → Playback → Chromecast**. Use only a
   trusted app. It can read the title, public artwork, track languages,
   time markers and the receiver-specific LAN video and subtitle links.
   The nonce correlates controls with the current media. It does not
   authenticate a third party's receiver code. Server-owned delivery
   requires server 3.6 for this option. Older servers use Google's player.
4. Start a movie, then select **Automatic**. Check skip, audio, subtitles,
   pause and reconnect using the sender or the server remote. Receivers
   that deliver directional keys to the page can also use its menu. Leave
   the ID empty to revert. The HTTPS page still needs permission and a
   route to the HTTP LAN relay. Some firmware limits mixed content,
   keyboard input or network hints. Verify the standard fallback as well.

The sender confirms version 1 on `urn:x-cast:app.kinora.playback.v1`
before sending media. A missing handshake or a rejected initial format
gets one stock receiver attempt for the same video, timestamp and text.
A stop or takeover cancels playback. On a changed transport, the sender
requires both the active media session and the same relay URL. Track
changes use a new LOAD at the confirmed playhead. Server changes retain
the reader but rotate the single-receiver grant and discard old segments.
A stale remote menu cannot change tracks on a different episode.

The Web Receiver reports its display capability and a downlink estimate
when available. Automatic quality can limit an encode to 720p on a small
display or a connection up to 5.5 Mbit/s. A server with multiple HLS
renditions uses Shaka's bandwidth adaptation. A single rendition cannot
switch quality seamlessly. The receiver requests 20 seconds of buffered
media, or 36 on a slower connection, and reports only the contiguous
buffer ahead. Direct Cast with no buffer reading can look up the next
episode. Preloading bytes requires a safe reserve and an existing
peer-to-peer choice. The personal server only warms authorised local
items in its queue. No provider keys are sent to the receiver.

Run `python3 scripts/test-cast-receiver.py --chromium /usr/bin/chromium`
for a network-isolated Chromium test with simulated CAF events. Run
`cargo test -p kinora-cast --lib receiver_tests::custom` on Linux for TLS
and HTTP tests with a simulated TV. Run
`python3 scripts/test-owned-cast.py target/debug/kinora-server LAN_IP --queue --web-tracks`
on an isolated Linux host to decode a different audio tone at the paused
position, switch captions off and back on, reject stale remote commands,
advance the queue and revoke the session. These checks do not register or
publish a Google receiver.

## Phone-controlled server delivery

With Automatic selected, a paired server can deliver library files and
[eligible Streams sources](USER_GUIDE.md#rd-and-public-torrents-through-the-home-server).
The sender forwards only the final temporary RD media link or the public
torrent info dictionary, hash and selected index to the chosen login.
The TV receives a receiver-bound HLS URL. It never needs a login token.
Check for **Video from** on the controller after the receiver starts.

Test a nonzero resume with embedded text. The stream master references
`text.m3u8`, the TV assigns the track ID and each four-second text
segment overlaps the video timeline. Check a cue over a segment boundary
and an interval with no dialogue. Disconnecting the server should
eventually return delivery to the sender on the same source. Disabling
torrent access on the server must leave RD delivery independent.

## Paired server delivery

With Automatic quality, choose the paired server under **Play from**.
It controls Cast V2, renews the receiver-bound HLS grant while the original
login remains valid. Enable **Play queued items on the server** to hand
over the library queue as well. Choose **Stop after this video** on the
TV remote to cancel it. [RD+ assistance](SERVER_API.md#real-debrid-permissions)
requires a separate temporary permission and a choice at handoff. Reconnecting from
another login of the same account must never issue a second LOAD. For RD+
use the [local HTTPS proxy](LINUX_SERVER.md#rd-over-https). For public
torrents enable `--allow-torrent-cast` explicitly. The sender transfers
external text cues and no provider API keys.

Run `python3 scripts/test-owned-cast.py /path/to/kinora-server LAN_IP --seconds 900 --queue`
on an isolated Linux test host with FFmpeg, OpenSSL and a free TCP 8009.
The simulated receiver requests and decodes each segment, checks Swedish
external cues delayed by 500 ms, then checks that a second login can pause
the original session. It finishes the first file, checks the next file's
audio frequency, delay and embedded Swedish text and verifies that the old
URL is denied. Revoking the owner must stop new segment requests.

For server-owned Cast, Kinora probes the original file, RD+ link or torrent.
It attempts to copy 8-bit H.264 up to 1080p and HEVC Main/Main 10 up to
2160p (excluding Dolby Vision). HEVC uses fragmented MP4 with the source
profile and level advertised in the playlist. Automatic quality for a
library file uses the original dimensions even when the phone preview
was downscaled. The receiver fetches segments on a separate random port
that only answers that TV. Allow incoming connections from the TV.

If the receiver rejects the copy or playback stalls, the server can switch
once to encoded HLS at the last confirmed position. A successful switch
preserves the existing remote, queue, audio and text choices. The log says
`casting the original video` for copy and `original video interrupted`
for mid-playback fallback. The server needs a working H.264 encoder for
fallback and enough bandwidth for the original bitrate when copying.

The default fixture uses 4:2:2 to exercise encoding. Run these additional
checks with a private test address assigned to the host. The last command
accelerates both the reader and simulated receiver, then checks the decoded
timeline and the configured 500 ms audio offset. Omit `--speed 12` for
real time.

```sh
python3 scripts/test-owned-cast.py target/debug/kinora-server LAN_IP --queue --copy hevc
python3 scripts/test-owned-cast.py target/debug/kinora-server LAN_IP --queue --copy hevc --reject
python3 scripts/test-owned-cast.py target/debug/kinora-server LAN_IP --queue --copy hevc --fallback
python3 scripts/test-owned-cast.py target/debug/kinora-server LAN_IP --queue --copy hevc --stall
python3 scripts/test-owned-cast.py target/debug/kinora-server LAN_IP --queue --copy h264 --seconds 5400 --speed 12
```

## How a sender resume works

1. Preserve the requested position between mpv opening a file and reporting
   its first time. Open the Default Media Receiver and prepare media in
   parallel. Kinora serves a private URL to the selected receiver. Signed
   URLs, torrent and provider credentials stay on the sender.
2. Seek at the input. For seekable movies of known duration, expose a fixed
   HLS VOD timeline from the selected scene through the end. Generate the
   actual files incrementally. This avoids the moving seek range of an
   unfinished EVENT playlist, where the receiver can start near a live edge.
   Unknown lengths still use the buffered EVENT path.
3. For H.264 stream copy, measure the preceding keyframe's timestamp in the
   same FFmpeg pass. Join its pre-roll into the first resource. Request only
   the small remaining offset inside that resource. For incompatible video,
   encode from the requested scene. Embedded text uses the same demuxer,
   and cues that cross the seek point are rebased onto the new timeline.
4. For a nonzero offset beyond 750 ms, load paused and check the receiver
   clock. Allow one absolute correction, then play if requested. If an
   incompatible receiver rejects the format, Automatic can use a different
   rendition at up to 720p. Select 720p to force H.264 and stereo AAC.
5. Seek inside available segments when possible. A larger jump or a jump
   before the current playlist starts creates a fresh URL at the requested
   position. Use Kinora's timeline to reach the whole film. A TV-side scrub
   outside the prepared segments needs both an HTTP segment request and a
   corresponding receiver time. A buffering timestamp of zero alone never
   resets the checkpoint.
6. Retain about a minute of played segments for retries. A steady FFmpeg
   read rate keeps the upstream connection active. On Android only audio
   and video pace reading, so long gaps in subtitles cannot stall the
   encoder. For RD+, retain at most 256 KiB from each edge of the open file
   for repeat probes. An interrupted read can resume twice, preserving the
   original end and checking Content-Range before appending bytes.
7. If the control socket drops, rejoin only the same receiver session.
   After a lost first LOAD acknowledgement, require the exact private URL.
   Restart at the last good position only when receiver reports confirm
   an unchanged playhead for eight seconds. A receiver can be fetching a
   new scene while the last report still says BUFFERING. The separate
   control timeout handles a silent receiver. A second stall within a
   minute of playback can escalate to a compatibility retry in Automatic.
   An explicit pause stops the stall timer. Stop cancels work in progress.

The receiver can fetch video without fetching its subtitles. Kinora
selects the receiver's text track ID and warns if no subtitle GET arrives.
A sender with prepared video waiting for a TV is distinct from an encoder
or upstream that has run out of playable video. A timeout without any
HTTP request suggests a firewall, VPN or guest Wi-Fi client isolation.
Never include signed URLs, relay URLs or credentials in issue reports.

## Design references

* [Cast media messages](https://developers.google.com/cast/docs/media/messages),
  [Cast HLS rules](https://developers.google.com/cast/docs/web_receiver/streaming_protocols)
  and [HLS start offsets](https://www.rfc-editor.org/rfc/rfc8216#section-4.3.5.2)
  describe the start position, seek range and precise start hint.
* [Netflix Open Connect](https://openconnect.netflix.com/Open-Connect-Overview.pdf)
  serves prepared media from nearby caches. [YouTube's encoding infrastructure](https://blog.youtube/inside-youtube/new-era-video-infrastructure/)
  prepares multiple renditions and its [player API](https://developers.google.com/youtube/iframe_api_reference)
  discusses seeking to keyframes. Neither service publishes its whole
  receiver implementation. Kinora may have only a single file or a
  torrent, so a cold seek still depends on source access and encoding speed.
* [Jellyfin's dynamic HLS controller](https://github.com/jellyfin/jellyfin/blob/master/Jellyfin.Api/Controllers/DynamicHlsController.cs)
  illustrates serving movie segments on demand. [VLC's Cast sender](https://github.com/videolan/vlc/blob/3.0.x/modules/stream_out/chromecast/cast.cpp)
  uses a local relay and conversion. [Shaka's playhead](https://github.com/shaka-project/shaka-player/blob/v4.16.8/lib/media/playhead.js)
  illustrates why a live seek range can move a movie's starting position.
* [Android MediaCodec](https://developer.android.com/reference/android/media/MediaCodec)
  documents that flushing an encoder has undefined behaviour. Kinora's
  Android FFmpeg build requests in-band headers from real frames for Cast,
  avoiding a dummy frame, end of stream and flush before the first picture.
  FFmpeg also sends [sync-frame requests](https://developer.android.com/reference/android/media/MediaCodec#PARAMETER_KEY_REQUEST_SYNC_FRAME)
  at the two-second boundaries. The muxer still cuts by time on Android
  if a device ignores those requests. The playlist deliberately makes
  no promise that every individual segment is independently decodable.

## Automated checks

Run `cargo test -p kinora-cast` with FFmpeg and libx264 installed. On Linux
the Cast V2 test also uses the OpenSSL command to make a temporary
loopback certificate. It drops a LOAD response, ignores the initial time,
stalls at a false zero and checks the next LOAD. A separate test decodes
the first fMP4 resource from Kinora's URL and checks the white scene and
Swedish cue at 12:00. The Android app tests extract the packaged FFmpeg on
native x86-64 emulators and decode the output of MediaCodec after a seek
in a 10-bit HEVC source. A valid playlist or an audio-only file cannot
pass the pixel checks.

## Local startup and interruption tests for 2.0

On Linux, use FFmpeg with libx264 and drawtext, OpenSSL and the Rust
toolchain. Run the measurements separately on an idle machine. Allow
roughly 400 MB for the clock file plus space for the build and relay.
Use a new absolute file path for the clock.

```sh
export KINORA_CAST_CLOCK="$PWD/clock-720.mkv"
sh scripts/cast-clock.sh "$KINORA_CAST_CLOCK" --720p
cargo test --locked -p kinora-cast --lib cast_startup_matrix -- --ignored --nocapture
cargo test --locked -p kinora-cast --lib cast_pause_and_sparse_subtitles -- --ignored
cargo test --locked -p kinora-cast --lib receiver_tests
cargo test --locked -p kinora-db --lib upgrade_and_restore_a_v193_stream_library
```

The startup test creates a fresh session per trial. It measures from
`Session::start` through TLS, the Cast LOAD, local HTTP requests for the
HLS manifests, video and Swedish WebVTT, and FFmpeg decoding one frame
at LOAD.currentTime. The three gray markers are distinct and only appear
within 0.75 seconds of each target. The test stops on a bad frame, missing
cue or failed session. It prints all times in milliseconds and checks the
19-of-20 budget independently for each combination. The input file and
operating system caches are shared. The results exclude source discovery,
network latency outside the host, receiver firmware and panel display time.

The paced test starts at 58 minutes. It stops consuming new segments for
120 seconds, checks the producer buffer, reconnects over HTTP, retries
the last fragment and continues through the Swedish cue at 60 minutes.
The regular receiver tests interrupt the TLS channel separately, including
a failed first reconnect. See the [local results and remaining release
checks](V2_VALIDATION.sv.md) before interpreting these numbers.

## Server segments and repeated reads in 3.2.0

Use the same clock file and keep `KINORA_CAST_CLOCK` set. The first test
requests one hour of four-second segments with Swedish subtitles. It
simulates bandwidth changes, measures the slowest requests and decodes
the video and audio at 42:08 separately. The second test serves the file
over local HTTPS. It checks a link renewal at 29:00, then compares the
packet timing and checksums from two readers with the local file across
twelve consecutive segments. The HTTPS server counts bytes sent even
when the client discards read-ahead on a seek.

```sh
cargo test --locked -p kinora-server --lib server_episode -- --ignored --nocapture
python3 scripts/check-stream-clock.py
```

See the [measurements and limitations in Swedish](V3_1_3_2_VALIDATION.sv.md).

## Optional tests on physical receivers

These examples are for troubleshooting on a TV. They are outside the
release criteria. All required Cast checks can use a simulated receiver.

### Physical receiver check

Use a trusted LAN and a video-capable Cast device. From the repository root,
generate a test video with two embedded SubRip tracks using FFmpeg with
libx264. The fixture is synthetic. Only the last 52 seconds contain motion.

```sh
work=$(mktemp -d)
cat > "$work/en.srt" <<'SRT'
1
00:37:05,000 --> 00:37:09,000
English at 37:06

2
00:37:11,000 --> 00:37:14,000
Second line

3
00:37:17,000 --> 00:37:20,000
Third line
SRT
sed 's/English/Svenska/' "$work/en.srt" > "$work/sv.srt"
ffmpeg -v error -f lavfi -i 'color=navy:s=160x96:r=24:d=2220 [c];testsrc2=s=160x96:r=24:d=52 [t];[c][t]concat=n=2:v=1:a=0' \
  -f lavfi -i anullsrc=r=48000:cl=stereo:d=2272 -i "$work/sv.srt" -i "$work/en.srt" \
  -map 0:v -map 1:a -map 2:s -map 3:s -r 24 -c:v libx264 -preset ultrafast -g 96 \
  -c:a aac -c:s srt -metadata:s:s:0 language=swe -metadata:s:s:1 language=eng "$work/test.mkv"
cargo run -p kinora-cast --example cast_probe -- 192.168.1.25 "$work/test.mkv"
```

Replace the example IP with the device's LAN IPv4 address. The probe also
accepts a loopback HTTP URL serving the fixture with byte ranges. To test
conversion, generate the same fixture with libx265, 10-bit yuv420p10le,
5.1 audio and AC-3, then append `--hevc` to the probe invocation.

The probe resumes at 37:06, selects the second subtitle stream and stops
after the receiver clock advances past 12 seconds. Check for moving video,
“English at 37:06” and “Second line” on the TV. A successful process exit
only verifies reported playback progress. Also test the Android build with
Automatic and 720p, a seek, a subtitle change, a paused load, and a blocked
return connection. Check that the phone stays paused on failure.

### Long playback check

Use the same fixture command above with `testsrc2=s=320x180:r=24:d=279`
as the video source and `anullsrc=r=48000:cl=stereo:d=279` for audio.
Replace the SRT timings with cues covering 01:19, 02:30 and 03:30.
Keep both tracks and pass `--long` after the file name. The probe starts
at 01:19 and requires 140 seconds of progress. Check for continuous
motion, the second subtitle track after two minutes, and normal stop.
Repeat with the HEVC fixture and `--long --hevc`. On Android repeat with a
remote source, including a pause of at least one minute and a resume.

### Twelve-minute resume and sparse subtitles

The commands below generate a seekable 16-minute clip at 23.976 fps with
a clock visible in the picture. FFmpeg needs the drawtext filter and a
default font. A long GOP puts 12:00 between keyframes. Leave the text
track silent for more than two minutes so a sparse cue cannot be used as
the pacing clock. Adjust the receiver address for your network.

```sh
work=$(mktemp -d)
cat > "$work/en.srt" <<'SRT'
1
00:11:58,000 --> 00:12:02,000
English at 12:00

2
00:14:21,000 --> 00:14:25,000
English after the gap
SRT
sed 's/English/Svenska/' "$work/en.srt" > "$work/sv.srt"
ffmpeg -v error -f lavfi -i 'testsrc2=size=320x180:rate=24000/1001:duration=960' \
  -f lavfi -i anullsrc=r=48000:cl=stereo:d=960 -i "$work/sv.srt" -i "$work/en.srt" \
  -map 0:v -map 1:a -map 2:s -map 3:s -vf "drawtext=text='%{pts\\:hms}':fontsize=28:fontcolor=white:box=1:x=40:y=70" \
  -c:v libx264 -preset ultrafast -g 205 -sc_threshold 0 -c:a aac -c:s srt \
  -metadata:s:s:0 language=swe -metadata:s:s:1 language=eng "$work/clock.mkv"
cargo run -p kinora-cast --example cast_probe -- 192.168.1.25 "$work/clock.mkv" \
  --long --start=720 --duration=960 --watch=150
```

Check the first **visible** time on the TV, including while paused. Look
for the English line at 12:00, continuous playback past 13:00 and the
second line at 14:21. Repeat with `--paused` (the probe starts playback
after verifying PAUSED), `--no-text`, and `--720p`. Add
`--seek=812.4 --watch=15` in place of `--watch=150` to jump after two
seconds, or use `--finish` to watch through the end. The probe checks the
receiver clock. You can also compare the sound and picture on the TV.

### Kinora 2.0 receiver checks

Generate one clock file for all three start points. The script requires
FFmpeg with libx264 and drawtext. It refuses to overwrite an existing file.

```sh
sh scripts/cast-clock.sh clock.mkv
cargo run -p kinora-cast --example cast_probe -- 192.168.1.25 clock.mkv \
  --long --start=1740 --duration=3660 --watch=190 --paused
```

The example probes a paused 29-minute start. Use the receiver's LAN IP and
repeat with `--start=0` and `--start=720`, with and without `--paused`, and
with and without `--720p`. A short beep and orange flash mark each second.
The two selectable subtitle tracks show Swedish and English cues at the
start, 12, 15, 29, 32 and 60 minutes. The probe selects English. On Android
select Swedish as well and check that the same language returns after a gap.

To compare receivers, run the Android app with each TV. Record the start point, quality,
source, pause state, time to first visible picture and the clock in that
picture. A recording of the phone and TV together makes the two times
comparable. Enable **Settings → About → Measure stream and Cast startup**
to compare the visible waiting stages with the recording. The stage totals
end when the receiver accepts playback. They cannot measure when pixels
appear on the TV. Keep cold starts and resumes separate.

For an optional one-hour run, start at zero, turn off the phone screen, pause for
two minutes and briefly interrupt the network. Check for the 60-minute
cue. Record any restart, time jump or loss of sync. The local fixture
checks timing. Repeat with a seekable HTTPS source, a verified RD+ source
and a seeded torrent to cover access and reconnection.
