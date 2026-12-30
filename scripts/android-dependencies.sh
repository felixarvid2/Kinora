#!/usr/bin/env bash
# Put what Kinora needs beside it on Android into
# src-tauri/gen/android/app/src/main/jniLibs/<abi>/:
#
#   libmpv.so and the FFmpeg libraries it uses, from the ready-made package
#   libffmpeg.so, libffprobe.so  the two programs a scan runs, built here
#
# An app may only run programs from its library folder, and only files named
# lib*.so are unpacked there, hence the names. The programs share FFmpeg
# libraries of their own (lib*_kinora.so): those that come with libmpv have no
# encoders or filters.
#
# Every download is a fixed version, checked against its SHA-256. To update
# one, change its version and checksum here and in src-tauri/android/THIRD-PARTY.txt.
#
# Needs NDK_HOME (r28 or later), make, nasm, curl, patch and unzip.
#   scripts/android-dependencies.sh [arm64-v8a] [armeabi-v7a] [x86_64]     (default: all)
set -euo pipefail
cd "$(dirname "$0")/../src-tauri"
: "${NDK_HOME:?set NDK_HOME to the Android NDK}"

MPV=1.1.0
MPV_SHA=20fd972e70d8e73bf8900d911f3ae0eeae354606baeb0fe58caa1a6380e196aa
FFMPEG=9.1
FFMPEG_SHA=1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433
API=26

abis=("$@")
[ ${#abis[@]} -gt 0 ] || abis=(arm64-v8a armeabi-v7a x86_64)
jni="$PWD/gen/android/app/src/main/jniLibs"
work="$PWD/android"
mkdir -p "$work/downloads"

fetch() { # file sha256 url...
  local file="$work/downloads/$1" sha="$2" url
  shift 2
  for url in "" "$@"; do
    [ -z "$url" ] || curl -fsSL --retry 3 --max-time 300 -o "$file" "$url" || continue
    if [ -f "$file" ] && echo "$sha *$file" | sha256sum -c --status; then return; fi
  done
  echo "$file could not be downloaded with the expected checksum" >&2
  exit 1
}
artifact="dev/jdtech/mpv/libmpv/$MPV/libmpv-$MPV.aar"
fetch libmpv.aar "$MPV_SHA" \
  "https://repo1.maven.org/maven2/$artifact" \
  "https://maven-central.storage-download.googleapis.com/maven2/$artifact"
fetch ffmpeg.tar.xz "$FFMPEG_SHA" "https://ffmpeg.org/releases/ffmpeg-$FFMPEG.tar.xz"

bin="$NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"

build_ffmpeg() { # abi
  local abi="$1" arch triple cpu=() build="$work/build/$1"
  case "$abi" in
    arm64-v8a) arch=aarch64 triple=aarch64-linux-android ;;
    # Television boxes with a 32-bit Android. Every one of them has NEON.
    armeabi-v7a) arch=arm triple=armv7a-linux-androideabi cpu=(--cpu=armv7-a --enable-neon) ;;
    x86_64) arch=x86_64 triple=x86_64-linux-android ;;
    *) echo "unknown ABI $abi" >&2; exit 1 ;;
  esac
  local stamp="$build/done-$FFMPEG_SHA-$(declare -f build_ffmpeg | sha256sum | cut -c1-16)"
  if [ ! -f "$stamp" ]; then
    rm -rf "$build"
    mkdir -p "$build/src"
    tar -xf "$work/downloads/ffmpeg.tar.xz" -C "$build/src" --strip-components=1
    (
      cd "$build/src"
      # A track with a long gap can read minutes ahead, then sleep at
      # the next cue. Pace on audio and video without dropping text.
      # Keep changes in the build function to invalidate cached binaries.
      patch --batch --fuzz=0 -p1 <<'DIFF'
--- a/fftools/ffmpeg_demux.c
+++ b/fftools/ffmpeg_demux.c
@@ -540,4 +540,7 @@ static void readrate_sleep(Demuxer *d)
         DemuxStream  *ds = ds_from_ist(ist);
         int64_t stream_ts_offset, pts, pts_diff;
+        // A sparse subtitle track is not a continuous clock.
+        if (ist->st->codecpar->codec_type == AVMEDIA_TYPE_SUBTITLE)
+            continue;
         if (ds->discard || ds->finished || ds->first_dts == AV_NOPTS_VALUE)
             continue;
DIFF
      # Some devices ignore the GOP interval. Forward forced pictures
      # to the NDK encoder as sync requests (AMediaCodec API 26).
      patch --batch --fuzz=0 -p1 <<'DIFF'
--- a/libavcodec/mediacodec_wrapper.h
+++ b/libavcodec/mediacodec_wrapper.h
@@ -251,2 +251,3 @@
 FFAMediaCodec* ff_AMediaCodec_createDecoderByType(const char *mime_type, int ndk);
+void ff_AMediaCodec_ndk_request_sync_frame(FFAMediaCodec *ctx);
 FFAMediaCodec* ff_AMediaCodec_createEncoderByType(const char *mime_type, int ndk);
--- a/libavcodec/mediacodec_wrapper.c
+++ b/libavcodec/mediacodec_wrapper.c
@@ -1966,3 +1966,14 @@
 } FFAMediaCodecNdk;
-
+
+void ff_AMediaCodec_ndk_request_sync_frame(FFAMediaCodec *ctx)
+{
+    FFAMediaCodecNdk *codec = (FFAMediaCodecNdk *)ctx;
+    AMediaFormat *params = AMediaFormat_new();
+    if (!params)
+        return;
+    AMediaFormat_setInt32(params, "request-sync", 0);
+    AMediaCodec_setParameters(codec->impl, params);
+    AMediaFormat_delete(params);
+}
+
 static const FFAMediaFormat media_format_ndk;
--- a/libavcodec/mediacodecenc.c
+++ b/libavcodec/mediacodecenc.c
@@ -825,2 +825,5 @@
     if (frame) {
+        if (s->use_ndk_codec && (avctx->flags2 & AV_CODEC_FLAG2_LOCAL_HEADER) &&
+            frame->pict_type == AV_PICTURE_TYPE_I && frame->pts > 0)
+            ff_AMediaCodec_ndk_request_sync_frame(codec);
         input_buf = ff_AMediaCodec_getInputBuffer(codec, index, &input_size);
DIFF
      # For HLS get SPS/PPS from real frames. MediaCodec flush after
      # the dummy frame's EOS is undefined for Android encoders.
      patch --batch --fuzz=0 -p1 <<'DIFF'
--- a/libavcodec/mediacodecenc.c
+++ b/libavcodec/mediacodecenc.c
@@ -946,2 +946,3 @@ static int mediacodec_generate_extradata(AVCodecContext *avctx)
-    if (!(avctx->flags & AV_CODEC_FLAG_GLOBAL_HEADER))
+    if (!(avctx->flags & AV_CODEC_FLAG_GLOBAL_HEADER) ||
+        (avctx->flags2 & AV_CODEC_FLAG2_LOCAL_HEADER))
         return 0;
DIFF
      # Reads everything; writes only what Kinora asks for: pictures (jpg,
      # png), Cast video, audio, HLS and WebVTT, MP4 for downloads. No network
      # beyond http, which reaches Kinora's own proxy on 127.0.0.1.
      ./configure --prefix="$build/out" --build-suffix=_kinora \
        --target-os=android --arch="$arch" "${cpu[@]}" --enable-cross-compile \
        --cc="$bin/$triple$API-clang" --cxx="$bin/$triple$API-clang++" \
        --ar="$bin/llvm-ar" --nm="$bin/llvm-nm" --ranlib="$bin/llvm-ranlib" --strip="$bin/llvm-strip" \
        --enable-gpl --enable-version3 --enable-shared --disable-static --enable-small \
        --disable-doc --disable-ffplay --disable-avdevice --disable-debug \
        --enable-jni --enable-mediacodec --disable-encoders --enable-encoder=h264_mediacodec,aac,mjpeg,png,rawvideo,pcm_s16le,wrapped_avframe,webvtt \
        --disable-muxers --enable-muxer=hls,mpegts,image2,mjpeg,mp4,mov,matroska,null,webvtt,pcm_s16le \
        --disable-protocols --enable-protocol=file,pipe,fd,http,tcp \
        --disable-filters --enable-filter=fps,thumbnail,scale,format,null,anull,aresample,adelay,atrim,asetpts,aformat,transpose,hflip,vflip,rotate,crop,tile,pad,setsar \
        --extra-ldflags='-Wl,-z,max-page-size=16384' > configure.log
      # The programs look for their libraries beside themselves. (Not the
      # libraries: make takes one more dollar from their flags.)
      echo "LDEXEFLAGS += -Wl,-rpath,'\$\$ORIGIN'" >> ffbuild/config.mak
      make -j"${JOBS:-$(nproc)}" > make.log 2>&1 || { tail -40 make.log >&2; exit 1; }
      make install >> make.log 2>&1
    )
    touch "$stamp"
    rm -rf "$build/src"
  fi
  cp "$build/out/bin/ffmpeg" "$jni/$abi/libffmpeg.so"
  cp "$build/out/bin/ffprobe" "$jni/$abi/libffprobe.so"
  cp "$build/out/lib/"lib*_kinora.so "$jni/$abi/"
  "$bin/llvm-strip" "$jni/$abi/"lib{ffmpeg,ffprobe}.so "$jni/$abi/"lib*_kinora.so
}

for abi in "${abis[@]}"; do
  mkdir -p "$jni/$abi"
  unzip -oqj "$work/downloads/libmpv.aar" "jni/$abi/*" -x '*/libplayer.so' -d "$jni/$abi"
  build_ffmpeg "$abi"
done
# What the app comes with and under which terms, inside the app too.
mkdir -p "$jni/../assets/licenses"
cp android/THIRD-PARTY.txt "$jni/../assets/licenses/"
cp ../LICENSE "$jni/../assets/licenses/GPL-3.0.txt"
ls -l "$jni"/*/
