#!/bin/sh
# Generate a seekable 61-minute Cast acceptance fixture with no external media.
set -eu
out=$1
size=320x180
case ${2:-} in
  --720p) size=1280x720 ;;
  "") ;;
  *) echo "Usage: $0 output.mkv [--720p]" >&2; exit 2 ;;
esac
work=$(mktemp -d)
trap 'rm -f "$work/en.srt" "$work/sv.srt"; rmdir "$work"' EXIT
cat > "$work/en.srt" <<'SRT'
1
00:00:00,000 --> 00:00:04,000
English 00:00

2
00:11:58,000 --> 00:12:04,000
English 12:00

3
00:14:58,000 --> 00:15:04,000
English 15:00

4
00:28:58,000 --> 00:29:04,000
English 29:00

5
00:31:58,000 --> 00:32:04,000
English 32:00

6
00:59:58,000 --> 01:00:04,000
English 60:00
SRT
sed 's/English/Svenska/' "$work/en.srt" > "$work/sv.srt"
# The flash and short tick mark each second. Keep long, non-integral GOPs
# so the resume positions land between keyframes. Distinct grayscale marks
# identify each start within 0.75 seconds in the decoded picture test.
ffmpeg -nostdin -n -v error \
  -f lavfi -i "color=c=0x101723:size=$size:rate=24000/1001:duration=3660" \
  -f lavfi -i "sine=frequency=600:sample_rate=48000:duration=3660,volume='if(lt(mod(t,1),0.08),0.5,0)':eval=frame" \
  -f lavfi -i "sine=frequency=900:sample_rate=48000:duration=3660,volume=0.1" \
  -i "$work/sv.srt" -i "$work/en.srt" \
  -map 0:v -map 1:a -map 3:s -map 4:s -map 2:a \
  -vf "drawbox=x=8:y=16:w=32:h=32:color=0x606060:t=fill:enable='lt(t,0.75)',\
drawbox=x=8:y=16:w=32:h=32:color=0xa0a0a0:t=fill:enable='lt(abs(t-720),0.75)',\
drawbox=x=8:y=16:w=32:h=32:color=white:t=fill:enable='lt(abs(t-1740),0.75)',\
drawbox=x=0:y=0:w=iw:h=8:color=orange:t=fill:enable='lt(mod(t,1),0.08)',drawtext=text='KINORA':fontsize=24:fontcolor=orange:x=(w-text_w)*(0.5+0.45*sin(t)):y=h-45,drawtext=text='%{pts\:hms}':fontsize=32:fontcolor=white:x=(w-text_w)/2:y=60" \
  -c:v libx264 -threads 2 -preset ultrafast -crf 20 -g 205 -sc_threshold 0 \
  -c:a aac -ac 2 -b:a 64k -c:s srt \
  -metadata:s:a:0 language=eng -metadata:s:a:1 language=swe \
  -metadata:s:s:0 language=swe -metadata:s:s:1 language=eng -f matroska "$out"
