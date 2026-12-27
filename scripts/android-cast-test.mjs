// Exercise the encoder from the APK on an Android emulator. A successful
// exit with an audio-only file is a regression, so decode the pictures too.
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

export function checkCastEncoder(apk, adb, shell, check) {
  // Translated ARM libraries run inside the app, not as shell executables.
  if (shell("getprop ro.kernel.qemu") !== "1" && shell("getprop ro.boot.qemu") !== "1") return;
  const abi = shell("getprop ro.product.cpu.abi");
  const contents = execFileSync("unzip", ["-Z1", apk], { encoding: "utf8" }).split("\n");
  if (abi !== "x86_64" || !contents.includes("lib/x86_64/libffmpeg.so")) return;
  const local = mkdtempSync(join(tmpdir(), "kinora-cast-"));
  const dir = shell("mktemp -d /data/local/tmp/kinora-cast-XXXXXXXX");
  if (!/^\/data\/local\/tmp\/kinora-cast-[a-zA-Z0-9]+$/.test(dir)) throw Error("No test directory");
  try {
    console.log("Testing Android MediaCodec with the FFmpeg binary from the APK");
    execFileSync("unzip", ["-qj", apk, "lib/x86_64/libffmpeg.so", "lib/x86_64/lib*_kinora.so", "-d", local]);
    // Red before 12:00, green for the first two seconds after resume, then
    // blue. A seek to a preceding keyframe or to the live edge cannot pass.
    writeFileSync(join(local, "sv.srt"), "1\n00:11:58,000 --> 00:12:02,000\nHej!\n\n");
    writeFileSync(join(local, "en.srt"), "1\n00:11:58,000 --> 00:12:02,000\nResume\n\n");
    execFileSync("ffmpeg", [
      "-v", "error", "-f", "lavfi", "-i", "color=c=red:size=320x180:rate=24:duration=728",
      "-f", "lavfi", "-i", "anullsrc=r=48000:cl=5.1:d=728", "-i", "sv.srt", "-i", "en.srt",
      "-map", "0:v", "-map", "1:a", "-map", "2:s", "-map", "3:s",
      "-vf", "drawbox=color=lime:t=fill:enable='gte(t,720)',drawbox=color=blue:t=fill:enable='gte(t,722)'",
      "-c:v", "libx265", "-preset", "ultrafast", "-pix_fmt", "yuv420p10le", "-g", "205",
      "-x265-params", "pools=none:frame-threads=2:log-level=error:scenecut=0",
      "-c:a", "ac3", "-b:a", "192k", "-c:s", "srt", "episode.mkv",
    ], { cwd: local, timeout: 100_000 });
    adb("push", ...readdirSync(local).filter((f) => /\.(so|mkv)$/.test(f)).map((f) => join(local, f)), dir + "/");
    shell(`chmod 700 ${dir}/libffmpeg.so`);
    for (const ext of ["ts", "m4s"]) {
      const flags = ext === "ts" ? "-hls_flags temp_file+split_by_time" :
        "-hls_segment_type fmp4 -hls_fmp4_init_filename init.mp4 -hls_flags temp_file+split_by_time";
      // Mirror transcode.rs, including input and output seeking and both
      // maps. This also covers non-16-aligned heights and a cue over 12:00.
      shell(`cd ${dir} && mkdir ${ext} && cd ${ext} && timeout 90 ../libffmpeg.so ` +
        "-nostdin -v error -readrate 1 -readrate_catchup 1.5 -readrate_initial_burst 16 " +
        "-copyts -start_at_zero -ss 717 -protocol_whitelist file -i ../episode.mkv " +
        "-map 0:0 -map 0:1 -dn -map_metadata -1 -map_chapters -1 -sn " +
        "-muxdelay 0 -avoid_negative_ts make_zero -ss 720 " +
        "-vf \"scale=w='min(iw,1280)':h='min(ih,720)':force_original_aspect_ratio=decrease:force_divisible_by=2,fps='clip(round(source_fps),24,30)'\" " +
        "-b:v 3000k -g 48 -force_key_frames 'expr:gte(t,n_forced*2)' -c:v h264_mediacodec -flags2:v +local_header -ndk_codec 1 -pix_fmt nv12 -bf 0 " +
        "-c:a aac -ac 2 -b:a 160k -f hls -hls_time 2 -hls_playlist_type event " +
        `${flags} -hls_segment_filename part%06d.${ext} index.m3u8 ` +
        "-map 0:3 -c:s webvtt -flush_packets 1 -fs 8388608 live.vtt");
      adb("pull", `${dir}/${ext}`, local);
      const cwd = join(local, ext);
      const index = readFileSync(join(cwd, "index.m3u8"), "utf8");
      const parts = [...index.matchAll(/#EXTINF:([\d.]+)/g)].map((m) => Number(m[1]));
      console.log(ext, "segment durations", parts);
      check(parts.length >= 4 && index.includes("#EXT-X-ENDLIST") && parts.slice(0, 3).every((n) => Math.abs(n - 2) < 0.1),
        `${ext} has two-second segments`, index);
      const cues = readFileSync(join(cwd, "live.vtt"), "utf8");
      check(cues.includes("Resume") && !cues.includes("Hej!"), "selected subtitle survives input seek", cues);
      const tracks = JSON.parse(execFileSync("ffprobe", [
        "-v", "error", "-show_entries", "stream=codec_name,channels", "-of", "json", "index.m3u8",
      ], { cwd, encoding: "utf8" })).streams;
      check(tracks.some((s) => s.codec_name === "h264") &&
        tracks.some((s) => s.codec_name === "aac" && s.channels === 2), "H.264 and stereo AAC", tracks);
      const pictures = JSON.parse(execFileSync("ffprobe", [
        "-v", "error", "-select_streams", "v:0", "-show_entries", "frame=key_frame,best_effort_timestamp_time",
        "-of", "json", "index.m3u8",
      ], { cwd, encoding: "utf8" })).frames;
      console.log(ext, "decoded pictures", pictures.length, "keyframes",
        pictures.filter((p) => p.key_frame).slice(0, 10).map((p) => p.best_effort_timestamp_time));
      check(pictures.length >= 7 * 24 && pictures[0].key_frame, "starts with a decodable keyframe", pictures[0]);
      const frames = execFileSync("ffmpeg", [
        "-v", "error", "-i", "index.m3u8", "-vf", "scale=2:2,format=rgb24", "-an", "-f", "rawvideo", "-",
      ], { cwd });
      check(frames.length >= 7 * 24 * 12, "decoder reaches the last second", frames.length / 12);
      check(frames[1] > 170 && frames[0] < 60 && frames[2] < 60, "first frame is at 12:00", [...frames.slice(0, 3)]);
      check(frames[3 * 24 * 12 + 2] > 170, "playback crosses the first segment boundary");
    }
  } finally {
    shell(`rm -rf ${dir}`);
    rmSync(local, { recursive: true, force: true });
  }
}
