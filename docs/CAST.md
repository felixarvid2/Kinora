# Checking Chromecast playback

A title on the TV confirms that the receiver got metadata. The receiver
still needs to connect back to Kinora and decode the media. Inspect these
steps separately when investigating a failure.

* Kinora uses Google's Default Media Receiver. For autoplay it waits for a
  successful video GET and an advancing PLAYING clock for the same media
  session. An intentional paused load can stay paused. See Google's
  [media messages](https://developers.google.com/cast/docs/media/messages).
* The relay serves a private URL to the selected receiver. The source URL
  stays on the sender. A timeout without an HTTP request suggests checking
  the LAN, a guest network, a firewall or VPN routing. Avoid sharing relay
  URLs and source credentials in issue reports.
* The video and subtitle playlists share a sliding HLS window. Kinora waits until at
  least one second remains available after subtracting three target
  durations, or until a short clip is complete. See the [Cast HLS rules](https://developers.google.com/cast/docs/web_receiver/streaming_protocols)
  and the [receiver SDK](https://www.gstatic.com/cast/sdk/libs/caf_receiver/v3/cast_receiver_framework.js)
  for the serialized segment format values.
* After an initial burst, FFmpeg reads at playback speed. An earlier
  double-speed remux could suspend the process for longer than the
  upstream read timeout. Kinora retires a segment from both playlists
  40 seconds after its end and keeps the file for another 20 seconds.
  If a Real-Debrid response breaks mid-transfer, the loopback proxy
  can request the remaining byte range twice on the same link.
* A frozen playback clock for 30 seconds or a premature FINISHED can
  trigger the same bounded recovery as a rejected format. An intentional
  pause does not trigger the clock timeout. A failure stays visible after
  the controls switch back to local playback.
* Automatic quality can retry a rejected stream with H.264 and stereo AAC
  in fragmented MP4, up to 720p. Select 720p to exercise this path directly.
  A missing subtitle download triggers a warning after a retry when a text
  track ID is available. The TV can keep playing.

[YouTube](https://support.google.com/youtube/answer/7640706?hl=en) and
[Netflix](https://help.netflix.com/en/node/23924) describe supported TV
playback and phone controls. Their public guides do not establish how their
private receivers handle arbitrary local files. A closer comparison is
[VLC's released Chromecast support](https://www.videolan.org/vlc/releases/3.0.0.html)
and its [local streaming and conversion code](https://github.com/videolan/vlc/blob/3.0.x/modules/stream_out/chromecast/cast.cpp).
A browser running [Shaka Player](https://developers.google.com/cast/docs/web_receiver/shaka_migration)
can check actual segment decoding, timing and text playback. It cannot
certify a particular receiver firmware or an Android hardware encoder.

## Physical receiver check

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

## Long playback check

Use the same fixture command above with `testsrc2=s=320x180:r=24:d=279`
as the video source and `anullsrc=r=48000:cl=stereo:d=279` for audio.
Replace the SRT timings with cues covering 01:19, 02:30 and 03:30.
Keep both tracks and pass `--long` after the file name. The probe starts
at 01:19 and requires 140 seconds of progress. Check for continuous
motion, the second subtitle track after two minutes, and normal stop.
Repeat with the HEVC fixture and `--long --hevc`. On Android repeat with a
remote source, including a pause of at least one minute and a resume.
