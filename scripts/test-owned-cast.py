#!/usr/bin/env python3
"""Check an installed Kinora server on an isolated Linux test host.
Use --seconds 900 for the unattended test. Requires a local private IP
with TCP 8009 free, FFmpeg and OpenSSL. No discovery or external TV.
"""
import argparse
import array
import http.client
import ipaddress
import json
import os
import shutil
from pathlib import Path
import secrets
import socket
import ssl
import struct
import subprocess
import tempfile
import threading
import time
from urllib.parse import urlparse


def varint(n):
    return bytes([n]) if n < 128 else bytes([128 | (n & 127)]) + varint(n >> 7)


def field(n, s):
    data = s.encode()
    return bytes([8 * n + 2]) + varint(len(data)) + data


def receive(sock):
    def read(n):
        buffer = bytearray()
        while len(buffer) < n:
            more = sock.recv(n - len(buffer))
            if not more:
                raise EOFError
            buffer.extend(more)
        return buffer

    def integer(data):
        result = shift = 0
        while True:
            b = next(data)
            result += (b & 127) << shift
            if b < 128:
                return result
            shift += 7

    size = struct.unpack(">I", read(4))[0]
    assert 0 < size < 1048576
    data = iter(read(size))
    fields = {}
    for key in data:
        if key & 7 == 0:
            integer(data)
        else:
            assert key & 7 == 2
            fields[key >> 3] = bytes(next(data) for _ in range(integer(data))).decode()
    return fields[4], json.loads(fields[6])


KINORA = "urn:x-cast:app.kinora.playback.v1"


def send(sock, namespace, data):
    source = "test-tv" if namespace.endswith(".media") or namespace == KINORA else "receiver-0"
    packet = (b"\x08\0" + field(2, source) + field(3, "sender-0") +
              field(4, namespace) + b"\x28\0" + field(6, json.dumps(data)))
    sock.sendall(struct.pack(">I", len(packet)) + packet)


def ffmpeg(*args, data=None):
    return subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-xerror", *args],
                          input=data, stdout=subprocess.PIPE, check=True, timeout=600).stdout


def make_film(folder, seconds, codec, second=False, alternate=False):
    rate = 6 if seconds >= 600 else 12
    args = ["-f", "lavfi", "-i", f"testsrc2=s=160x96:r={rate}:d={seconds}",
            "-f", "lavfi", "-i", f"sine=f=400:d={seconds}"]
    if second:
        (folder / "test.srt").write_text("1\n00:00:00,700 --> 00:00:02,200\nNästa film\n")
        args += ["-f", "lavfi", "-i", f"sine=f=800:d={seconds}", "-i", str(folder / "test.srt"),
                 "-map", "0:v", "-map", "1:a", "-map", "2:a", "-map", "3:s",
                 "-metadata:s:a:0", "language=fra", "-metadata:s:a:1", "language=eng",
                 "-metadata:s:s:0", "language=swe", "-c:s", "srt"]
    elif alternate:
        args += ["-f", "lavfi", "-i", f"sine=f=800:d={seconds}", "-map", "0:v", "-map", "1:a", "-map", "2:a",
                 "-metadata:s:a:0", "language=eng", "-metadata:s:a:1", "language=eng"]
    else:
        args += ["-metadata:s:a:0", "language=eng"]
    # The default deliberately requires server encoding. Copy tests
    # exercise a second port, fragmented MP4, and both subtitle paths.
    if codec == "hevc":
        args += ["-c:v", "libx265", "-pix_fmt", "yuv420p10le",
                 "-x265-params", "pools=none:bframes=0:log-level=error"]
    else:
        args += ["-c:v", "libx264", "-pix_fmt", "yuv420p" if codec else "yuv422p"]
    ffmpeg(*args, "-threads", "2", "-preset", "ultrafast", "-g", str(rate * 2),
           "-c:a", "aac", str(folder / ("Second (2026).mkv" if second else "First (2026).mkv")))


def request(host, path, body=None, token=None, status=200, method=None, raw=False):
    conn = http.client.HTTPConnection(host, timeout=25)
    try:
        headers = {"Content-Type": "application/json"}
        if token:
            headers["Authorization"] = "Bearer " + token
        conn.request(method or ("GET" if body is None else "POST"), path,
                     None if body is None else json.dumps(body), headers)
        res = conn.getresponse()
        data = res.read()
        assert res.status == status, (res.status, status, data[:150])
        return data if raw or not data else json.loads(data)
    finally:
        conn.close()


def until(check, timeout=10):
    start = time.monotonic()
    while time.monotonic() - start < timeout:
        if value := check():
            return value
        time.sleep(0.08)
    raise AssertionError(f"Timeout waiting for {check}")


def test(root, args, host):
    length = args.seconds + (1 if args.copy and not args.fallback else 25)

    def api(path, *a, **kw):
        return request(host, "/api/" + path, *a, **kw)

    def alive():
        try:
            return api("health")
        except OSError:
            return None

    def part(url, name, status=200):
        parsed = urlparse(url)
        assert parsed.hostname == args.address and parsed.scheme == "http" and parsed.path.endswith("master.m3u8")
        return request(parsed.netloc, parsed.path.rsplit("/", 1)[0] + "/" + name, status=status, raw=True)

    def expired(url):
        try:
            part(url, "master.m3u8", 404)
        except (ConnectionRefusedError, ConnectionResetError):
            pass  # The private relay's listener disappears with the session.

    def decode(url, index, init):
        if init:
            fragment = part(url, f"part{index:06}.m4s")
            if url == loads[0]:
                with (root / "received.mp4").open("ab") as out:
                    out.write(fragment)
            if index:
                return None  # Decode the entire collected file in one pass below.
            payload = init + fragment
        else:
            payload = part(url, f"low-{index}.ts")
        return ffmpeg("-i", "pipe:0", "-map", "0:v", "-f", "null", "-",
                      "-map", "0:a", "-ac", "1", "-ar", "8000", "-f", "s16le", "pipe:1", data=payload)

    until(alive)
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    tls.load_cert_chain(root / "cert.pem", root / "key.pem")
    listener = socket.create_server((args.address, 8009))
    listener.settimeout(45)
    loads, segments, errors = [], [], []
    played = threading.Event()
    playing, paused, finish, second, revoked = (threading.Event() for _ in range(5))

    def receiver():
        try:
            changes = 3 if args.web_tracks else 0
            for attempt in range(1 + int(args.queue) + int(args.fallback) + changes):
                retry = args.fallback and attempt == 1
                turn = int(attempt > int(args.fallback) + changes)
                changing = 0 < attempt <= changes
                challenge = None
                init = None
                with tls.wrap_socket(listener.accept()[0], server_side=True) as sock:
                    sock.settimeout(30)
                    sent_last = False
                    speed = 1
                    state = "IDLE"
                    position = 0.
                    clock = None
                    last = -1
                    url = None
                    while True:
                        try:
                            ns, d = receive(sock)
                        except (EOFError, ConnectionResetError, BrokenPipeError):
                            if attempt < changes and state == "PAUSED":
                                break
                            if args.stall and not attempt and state == "BUFFERING":
                                break  # Sender closed the stalled copy before reloading.
                            raise
                        kind = d["type"]
                        if ns.endswith(".connection"):
                            continue
                        if ns.endswith(".heartbeat"):
                            send(sock, ns, {"type": "PONG"})
                            continue
                        if ns.endswith(".receiver"):
                            app = {"appId": "A1B2C3D4" if args.web_tracks else "CC1AD845", "transportId": "test-tv"}
                            send(sock, ns, {"type": "RECEIVER_STATUS", "status": {"applications": [app]}})
                            continue
                        if ns == KINORA:
                            assert args.web_tracks and kind == "HELLO" and d["version"] == 1
                            challenge = d["nonce"]
                            send(sock, ns, {"type": "READY", "nonce": challenge, "version": 1, "height": 1080, "kbps": 8000})
                            continue
                        assert ns.endswith(".media")
                        if kind == "LOAD":
                            assert url is None
                            url = d["media"]["contentId"]
                            loads.append(url)
                            if args.web_tracks:
                                info = d["media"]["customData"]["kinora"]
                                assert challenge and info["nonce"] == challenge
                                assert info["swedish"] and bool(info["jumps"]) == (not turn)
                                assert any(t["audio"] and t["language"] == "en" for t in info["tracks"])
                                assert not any(key in json.dumps(info) for key in ["Hej världen", "http", "mkv"])
                                if changing:
                                    assert not d["autoplay"] and abs(d["currentTime"] - confirmed) < .1
                                    expired(loads[-2])
                            master = part(url, "master.m3u8")
                            if args.copy and not retry:
                                assert urlparse(url).netloc != host
                                assert (b"hvc1." if args.copy == "hevc" else b"avc1.") in master, master
                                assert d["media"]["hlsVideoSegmentFormat"] == "fmp4"
                                assert b"part000000.m4s" in part(url, "index.m3u8")
                                init = part(url, "init.mp4")
                                if not turn:
                                    (root / "received.mp4").write_bytes(init)
                                    track = d["media"]["tracks"][0]
                                    assert track["language"] == "sv" and d["activeTrackIds"] == [track["trackId"]]
                                    cues = part(url, "subtitles.vtt")
                                    # The fMP4 clock starts at the first keyframe. The
                                    # fixture has an AAC priming packet before it.
                                    start_time = float(cues.split(b" --> ")[0].split(b":")[-1])
                                    assert abs(start_time - 5) < .05 and "Hej världen".encode() in cues, cues
                                else:
                                    assert b"index_vtt.m3u8" in master
                                    assert "Nästa film".encode() in part(url, "part000000.vtt")
                            elif changing and attempt == 2:
                                assert b"text.m3u8" not in master
                            else:
                                assert urlparse(url).netloc == host and b"text.m3u8" in master
                                assert b"low-0.ts" in part(url, "low.m3u8")
                                assert b"text-0.vtt" in part(url, "text.m3u8")
                                if not turn:
                                    cues = part(url, "text-1.vtt")
                                    assert b"00:00:05.000" in cues and "Hej världen".encode() in cues, cues
                                else:
                                    assert "Nästa film".encode() in part(url, "text-0.vtt")
                            if args.reject and not attempt:
                                confirmed = 0.
                                send(sock, ns, {"type": "LOAD_FAILED", "requestId": d["requestId"]})
                                break
                            if retry:
                                assert abs(d["currentTime"] - confirmed) < .1, (confirmed, d["currentTime"])
                                expired(loads[0])
                                print(f"PASS: switched to encoded HLS at {confirmed:.2f}s", flush=True)
                            position = d.get("currentTime", 0)
                            state = "PLAYING" if d["autoplay"] else "PAUSED"
                            if changing:
                                # Decode the rendition at the actual resume point.
                                # The switch must not reuse the original 400 Hz audio.
                                last = int(position // 4)
                                samples = array.array("h", decode(url, last, None))
                                tone = samples[8000:16001]
                                cycles = sum(a < 0 <= b for a, b in zip(tone, tone[1:]))
                                assert abs(cycles - 800) <= 15, cycles
                        elif kind == "STOP":
                            return
                        elif kind in ("PAUSE", "PLAY"):
                            state = "PAUSED" if kind == "PAUSE" else "PLAYING"
                        else:
                            assert kind == "GET_STATUS", kind
                        if state == "PLAYING":
                            if clock is None:
                                clock = time.monotonic() - position / speed
                            # Keep polling the receiver when FFmpeg cannot quite
                            # follow the accelerated clock. Never acknowledge a
                            # position until its fragments have arrived.
                            position = min(length - .1, (time.monotonic() - clock) * speed)
                            if speed > 1:
                                position = min(position, (last + 1) * 2 + 10)
                            if not turn and position >= 1 and speed != args.speed:
                                speed = args.speed
                                clock = time.monotonic() - position / speed
                        else:
                            clock = None
                        if args.stall and not attempt and position >= 5:
                            state = "BUFFERING"
                        elif args.fallback and not attempt and position >= 5:
                            send(sock, ns, {"type": "MEDIA_STATUS", "status": [{
                                "mediaSessionId": 1, "playerState": "IDLE", "idleReason": "ERROR"}]})
                            break
                        if state != "BUFFERING":
                            confirmed = position
                        while not sent_last and last < int(position // (2 if init else 4)):
                            last += 1
                            if speed > 1 and last % 300 == 0:
                                print(f"Reading fragment {last} at {last*2}s", flush=True)
                            pcm = decode(url, last, init)
                            segments.append((turn, last))
                            if (turn or init) and last == 0:
                                samples = array.array("h", pcm)
                                onset = next(i for i, v in enumerate(samples) if abs(v) > 400) / 8000
                                assert .45 <= onset <= .60, onset
                                tone = samples[8000:16001]
                                cycles = sum(a < 0 <= b for a, b in zip(tone, tone[1:]))
                                assert abs(cycles - (800 if turn else 400)) <= 15, cycles
                                if turn:
                                    expired(loads[-2])
                                    second.set()
                        if state == "PLAYING" and not turn:
                            playing.set()
                        if state == "PAUSED" and playing.is_set():
                            paused.set()
                        if finish.is_set() and not turn and (sent_last or kind == "PLAY"):
                            # Simulate the last confirmed picture before FINISHED.
                            # Drain the final fragments before advancing.
                            if init and not sent_last:
                                for n in range(last + 1, (length+1)//2):
                                    decode(url, n, init)
                                    segments.append((turn, n))
                            position = length
                            state = "IDLE" if sent_last else "PLAYING"
                            sent_last = True
                        item = {"mediaSessionId": 1 + turn, "currentTime": position, "playerState": state,
                                "media": {"contentId": url}, "idleReason": "FINISHED"}
                        send(sock, ns, {"type": "MEDIA_STATUS", "requestId": d.get("requestId", 0), "status": [item]})
                        if not turn and position >= args.seconds:
                            played.set()
                        if state == "IDLE":
                            break
        except Exception as e:
            if not revoked.is_set():
                errors.append(e)
        finally:
            listener.close()

    def wait(event, seconds=30):
        def check():
            if errors:
                raise errors[0]
            return event.is_set()
        until(check, seconds)

    def login(name, device):
        return api("auth/login", {"name": name, "password": args.password, "client": device})["token"]

    owner = login("Admin", "phone")
    other = login("Other", "separate")
    remote = login("Admin", "paired")
    library = sorted(api("items/query", {"kinds": ["movie"]}, owner), key=lambda x: x["title"])
    assert len(library) == 1 + int(args.queue), library
    start = {"item": library[0]["id"], "queue": [item["id"] for item in library[1:]], "paused": False,
             "target": {"receiver": args.address, "durationMs": length * 1000, "audio": 1,
                        "delayMs": 500, "audioDelayMs": 500},
             "language": "sv", "audioLanguage": "en", "positionMs": 0,
             "externalVtt": "WEBVTT\n\n00:00:04.500 --> 00:00:06.500\nHej världen\n"}
    if args.web_tracks:
        assert api("me/cast?capabilities=true", token=owner)["presentation"] == 1
        start["presentation"] = {"appId": "A1B2C3D4", "swedish": True,
            "jumps": [{"kind": "intro", "start": 2, "end": 7}]}
        start["preload"] = True
    rd = {**start, "item": None, "queue": [], "source": {"kind": "rd", "link": "https://invalid.example"}}
    api("me/cast", rd, owner, 403)
    api("me/cast", {**rd, "apiKey": "reject"}, owner, 422, raw=True)
    thread = threading.Thread(target=receiver, daemon=True)
    thread.start()
    started = time.monotonic()
    opened = api("me/cast", start, owner)
    control = "me/cast/" + opened["id"]
    assert api("me/cast", token=other) == []
    api(control, {"action": "stop"}, other, 404)
    wait(playing)
    until(lambda: api("me/cast", token=owner)[0]["phase"] == "playing", 25)
    print(f"Started in {time.monotonic() - started:.3f}s. Playing {args.seconds}s at {args.speed}x without phone requests", flush=True)
    end = time.monotonic() + args.seconds / args.speed
    while time.monotonic() < end:
        if errors:
            raise errors[0]
        time.sleep(.2)
    if args.speed > 1:
        wait(played, max(30, args.seconds / args.speed))
    # A format switch includes a second startup. Wait for actual progress.
    if args.fallback or args.speed > 1:
        def caught_up():
            if errors:
                raise errors[0]
            return api("me/cast", token=remote)[0]["positionMs"] >= (args.seconds - 3) * 1000
        until(caught_up, 25)
    began = time.monotonic()
    listing = api("me/cast", token=remote)
    assert len(listing) == 1 and listing[0]["id"] == opened["id"] and listing[0]["phase"] == "playing", listing
    assert listing[0]["positionMs"] >= (args.seconds - 3) * 1000, listing
    api(control, {"action": "pause"}, remote)
    wait(paused, 5)
    elapsed = time.monotonic() - began
    assert elapsed < 5 and len(loads) == 1 + int(args.fallback)
    assert len(segments) >= args.seconds // 4
    item = "items/" + str(library[0]["id"])
    until(lambda: (api(item, token=remote)["positionMs"] or 0) >= (args.seconds - 3) * 1000)
    assert not api(item, token=other)["positionMs"]
    if args.web_tracks:
        def reloaded():
            if errors:
                raise errors[0]
            row = api("me/cast", token=remote)[0]
            return row if row["phase"] == "playing" and row["paused"] and row["revision"] > version else None
        until(lambda: api("me/cast",token=remote)[0]["paused"])
        view = api("me/cast", token=remote)[0]
        position = view["positionMs"]
        version = view["revision"]
        api(control, {"action":"track","audio":True,"id":888,"revision":version}, remote, 400)
        sidecar = next(t["id"] for t in view["tracks"] if not t["audio"])
        for audio, track in [(True,3),(False,None),(False,sidecar)]:
            command = {"action":"track","audio":audio,"id":track,"revision":version}
            api(control, command, remote)
            view = until(reloaded, 25)
            assert abs(view["positionMs"] - position) < 100 and view["id"] == opened["id"]
            selected = [t["id"] for t in view["tracks"] if t["audio"] == audio and t["selected"]]
            assert selected == ([] if track is None else [track])
            api(control, command, remote, 400)  # stale menu
            version = view["revision"]
        print("PASS: swapped decoded audio and toggled transferred captions at the same paused scene")
    if args.queue:
        finish.set()
        api(control, {"action": "play"}, remote)
        wait(second)
        def advanced():
            current = api("me/cast", token=remote)[0]
            return current["phase"] == "playing" and current["item"] == library[1]["id"] and current["id"] == opened["id"]
        until(advanced)
        finished = api(item, token=remote)
        assert finished["watched"] and finished["playCount"] == 1, finished
        assert not api(item, token=other)["watched"]
        print("PASS: queue advanced with English audio, 500 ms delay and Swedish embedded text")
    dev = next(d for d in api("me/devices", token=remote) if d[1] == "phone")
    revoked.set()
    api("me/devices/" + str(dev[0]), token=remote, method="DELETE", status=204)
    until(lambda: api("me/cast", token=remote)[0]["phase"] == "stopped")
    expired(loads[-1])
    api("me/cast", token=owner, status=401)
    if args.copy and not args.fallback:
        check_received(root / "received.mp4", args.seconds, args.queue)
    print(f"PASS: {len(segments)} segments, {len(loads)} LOADs, rejoined and paused in {elapsed:.3f}s, revoked")


def check_received(path, seconds, complete):
    # Decode every downloaded frame and compare the ends of the audio
    # and video timelines. The first audible sample is checked separately.
    ffmpeg("-i", str(path), "-map", "0:v", "-map", "0:a", "-f", "null", "-")
    # Fragmented MP4 stream.duration can omit the last AAC fragment.
    # Measure presentation timestamps for both streams instead.
    ends = [0., 0.]
    with subprocess.Popen(["ffprobe", "-v", "error", "-show_packets",
                           "-show_entries", "packet=stream_index,pts_time,duration_time",
                           "-of", "csv=p=0", str(path)], stdout=subprocess.PIPE, text=True) as probe:
        for line in probe.stdout:
            track, pts, duration, *_ = line.split(",")
            i = int(track)
            if i == 1 and ends[i]:
                assert abs(float(pts) - ends[i]) < .05, (pts, ends)
            ends[i] = max(ends[i], float(pts) + float(duration))
        assert probe.wait() == 0
    video, audio = ends
    assert video >= seconds - 2, ends
    if complete:
        assert .40 < audio - video < .65, ends
    print(f"PASS: decoded {video:.2f}s, audio ends {audio - video:.3f}s after video")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary")
    parser.add_argument("address")
    parser.add_argument("--copy", choices=["h264", "hevc"])
    parser.add_argument("--speed", type=int, default=1, choices=range(1, 17),
                        help="accelerate both FFmpeg input pacing and the simulated receiver clock")
    failures = parser.add_mutually_exclusive_group()
    failures.add_argument("--reject", action="store_true", help="reject the first copied LOAD before playback")
    failures.add_argument("--fallback", action="store_true", help="reject the copied stream after five seconds")
    failures.add_argument("--stall", action="store_true", help="keep buffering after five seconds")
    parser.add_argument("--queue", action="store_true")
    parser.add_argument("--web-tracks", action="store_true", help="exercise the Web Receiver and change audio and subtitles")
    parser.add_argument("--seconds", type=int, default=12)
    args = parser.parse_args()
    args.fallback = args.fallback or args.stall or args.reject
    if args.web_tracks and (args.copy or args.fallback):
        parser.error("--web-tracks requires server encoding")
    if args.speed > 1 and (not args.copy or not args.queue or args.fallback):
        parser.error("--speed needs --copy and --queue without --fallback")
    if args.fallback and (not args.copy or args.seconds < 10):
        parser.error("--reject, --fallback and --stall require --copy and at least 10 seconds")
    address = ipaddress.IPv4Address(args.address)
    assert address.is_private and not address.is_loopback and args.seconds >= 8
    with tempfile.TemporaryDirectory() as work:
        root = Path(work)
        films = root / "films"
        films.mkdir()
        make_film(films, args.seconds + (1 if args.copy and not args.fallback else 25), args.copy,
                  alternate=args.web_tracks)
        if args.queue:
            make_film(films, 24, args.copy, True)
        subprocess.run(["openssl", "req", "-x509", "-nodes", "-newkey", "rsa:2048", "-days", "1",
                        "-subj", "/CN=test", "-keyout", "key.pem", "-out", "cert.pem"],
                       cwd=root, check=True, stderr=subprocess.PIPE)
        binary = [args.binary, "--data-dir", str(root / "server")]
        args.password = secrets.token_hex(18)
        for name in ["Admin", "Other"]:
            subprocess.run([*binary, "add-user", name, "--admin", "--password-stdin"],
                           check=True, input=args.password + "\n", text=True)
        subprocess.run([*binary, "add-library", "Films", "--kind", "movies", str(films)], check=True)
        subprocess.run([*binary, "scan", "Films", "--no-thumbnails"], check=True)
        with socket.socket() as sock:
            sock.bind((args.address, 0))
            host = f"{args.address}:{sock.getsockname()[1]}"
        env = os.environ.copy()
        if args.speed > 1:
            # Only change the speed of the test clock. The server, output
            # timestamps, relay, and decoding are the production paths.
            wrapper = root / "ffmpeg"
            wrapper.write_text("#!/usr/bin/env python3\nimport os, sys\n"
                               f"cmd = [{shutil.which('ffmpeg')!r}, *sys.argv[1:]]\n"
                               "if '-readrate' in cmd:\n"
                               f"    cmd[cmd.index('-readrate')+1] = '{args.speed}'\n"
                               "    if '-readrate_catchup' in cmd:\n"
                               f"        cmd[cmd.index('-readrate_catchup')+1] = '{args.speed * 1.5}'\n"
                               "os.execv(cmd[0], cmd)\n")
            wrapper.chmod(0o700)
            env["KINORA_FFMPEG_DIR"] = str(root)
        process = subprocess.Popen([*binary, "serve", "--bind", host, "--allow-lan"], env=env)
        try:
            test(root, args, host)
        finally:
            process.terminate()
            process.wait(timeout=10)


if __name__ == "__main__":
    main()
