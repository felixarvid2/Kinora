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


def send(sock, namespace, data):
    source = "test-tv" if namespace.endswith(".media") else "receiver-0"
    packet = (b"\x08\0" + field(2, source) + field(3, "sender-0") +
              field(4, namespace) + b"\x28\0" + field(6, json.dumps(data)))
    sock.sendall(struct.pack(">I", len(packet)) + packet)


def ffmpeg(*args, data=None):
    return subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-xerror", *args],
                          input=data, stdout=subprocess.PIPE, check=True, timeout=90).stdout


def make_film(folder, seconds, second=False):
    args = ["-f", "lavfi", "-i", f"testsrc2=s=240x144:r=12:d={seconds}",
            "-f", "lavfi", "-i", f"sine=f=400:d={seconds}"]
    if second:
        (folder / "test.srt").write_text("1\n00:00:00,700 --> 00:00:02,200\nNästa film\n")
        args += ["-f", "lavfi", "-i", f"sine=f=800:d={seconds}", "-i", str(folder / "test.srt"),
                 "-map", "0:v", "-map", "1:a", "-map", "2:a", "-map", "3:s",
                 "-metadata:s:a:0", "language=fra", "-metadata:s:a:1", "language=eng",
                 "-metadata:s:s:0", "language=swe", "-c:s", "srt"]
    else:
        args += ["-metadata:s:a:0", "language=eng"]
    # 4:2:2 is not for a TV: the server has to encode it, which is tested here.
    ffmpeg(*args, "-c:v", "libx264", "-pix_fmt", "yuv422p", "-threads", "2", "-preset", "ultrafast", "-g", "24",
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
    def api(path, *a, **kw):
        return request(host, "/api/" + path, *a, **kw)

    def alive():
        try:
            return api("health")
        except OSError:
            return None

    def part(url, name, status=200):
        parsed = urlparse(url)
        assert parsed.netloc == host and parsed.scheme == "http" and parsed.path.endswith("master.m3u8")
        return request(host, parsed.path.rsplit("/", 1)[0] + "/" + name, status=status, raw=True)

    def decode(url, index):
        payload = part(url, f"low-{index}.ts")
        return ffmpeg("-i", "pipe:0", "-map", "0:v", "-f", "null", "-",
                      "-map", "0:a", "-ac", "1", "-ar", "8000", "-f", "s16le", "pipe:1", data=payload)

    until(alive)
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    tls.load_cert_chain(root / "cert.pem", root / "key.pem")
    listener = socket.create_server((args.address, 8009))
    listener.settimeout(45)
    loads, segments, errors = [], [], []
    playing, paused, finish, second, revoked = (threading.Event() for _ in range(5))

    def receiver():
        try:
            for turn in range(1 + int(args.queue)):
                with tls.wrap_socket(listener.accept()[0], server_side=True) as sock:
                    sock.settimeout(30)
                    sent_last = False
                    state = "IDLE"
                    position = 0.
                    clock = None
                    last = -1
                    url = None
                    while True:
                        ns, d = receive(sock)
                        kind = d["type"]
                        if ns.endswith(".connection"):
                            continue
                        if ns.endswith(".heartbeat"):
                            send(sock, ns, {"type": "PONG"})
                            continue
                        if ns.endswith(".receiver"):
                            app = {"appId": "CC1AD845", "transportId": "test-tv"}
                            send(sock, ns, {"type": "RECEIVER_STATUS", "status": {"applications": [app]}})
                            continue
                        assert ns.endswith(".media")
                        if kind == "LOAD":
                            assert url is None
                            url = d["media"]["contentId"]
                            loads.append(url)
                            assert b'text.m3u8' in part(url, "master.m3u8")
                            assert b'low-0.ts' in part(url, "low.m3u8")
                            assert b'text-0.vtt' in part(url, "text.m3u8")
                            if turn == 0:
                                cues = part(url, "text-1.vtt")
                                assert b"00:00:05.000" in cues and "Hej världen".encode() in cues, cues
                            else:
                                assert "Nästa film".encode() in part(url, "text-0.vtt")
                            position = d.get("currentTime", 0)
                            state = "PLAYING" if d["autoplay"] else "PAUSED"
                        elif kind == "STOP":
                            return
                        elif kind in ("PAUSE", "PLAY"):
                            state = "PAUSED" if kind == "PAUSE" else "PLAYING"
                        else:
                            assert kind == "GET_STATUS", kind
                        if state == "PLAYING":
                            if clock is None:
                                clock = time.monotonic() - position
                            position = time.monotonic() - clock
                        else:
                            clock = None
                        while not sent_last and last < int(position // 4):
                            last += 1
                            pcm = decode(url, last)
                            segments.append((turn, last))
                            if turn and last == 0:
                                samples = array.array("h", pcm)
                                onset = next(i for i, v in enumerate(samples) if abs(v) > 400) / 8000
                                assert .45 <= onset <= .60, onset
                                tone = samples[8000:16001]
                                cycles = sum(a < 0 <= b for a, b in zip(tone, tone[1:]))
                                assert 785 <= cycles <= 815, cycles
                                part(loads[0], "low-0.ts", 404)
                                second.set()
                        if state == "PLAYING" and not turn:
                            playing.set()
                        if state == "PAUSED" and playing.is_set():
                            paused.set()
                        if finish.is_set() and not turn and (sent_last or kind == "PLAY"):
                            # Simulate the last confirmed picture before FINISHED.
                            position = args.seconds + 25
                            state = "IDLE" if sent_last else "PLAYING"
                            sent_last = True
                        item = {"mediaSessionId": 1 + turn, "currentTime": position, "playerState": state,
                                "media": {"contentId": url}, "idleReason": "FINISHED"}
                        send(sock, ns, {"type": "MEDIA_STATUS", "requestId": d.get("requestId", 0), "status": [item]})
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
             "target": {"receiver": args.address, "durationMs": (args.seconds + 25) * 1000, "audio": 1,
                        "delayMs": 500, "audioDelayMs": 500},
             "language": "sv", "audioLanguage": "en", "positionMs": 0,
             "externalVtt": "WEBVTT\n\n00:00:04.500 --> 00:00:06.500\nHej världen\n"}
    rd = {**start, "item": None, "queue": [], "source": {"kind": "rd", "link": "https://invalid.example"}}
    api("me/cast", rd, owner, 403)
    api("me/cast", {**rd, "apiKey": "reject"}, owner, 422, raw=True)
    thread = threading.Thread(target=receiver, daemon=True)
    thread.start()
    opened = api("me/cast", start, owner)
    control = "me/cast/" + opened["id"]
    assert api("me/cast", token=other) == []
    api(control, {"action": "stop"}, other, 404)
    wait(playing)
    until(lambda: api("me/cast", token=owner)[0]["phase"] == "playing", 25)
    print(f"Playing for {args.seconds}s without any phone requests", flush=True)
    end = time.monotonic() + args.seconds
    while time.monotonic() < end:
        if errors:
            raise errors[0]
        time.sleep(.2)
    began = time.monotonic()
    listing = api("me/cast", token=remote)
    assert len(listing) == 1 and listing[0]["id"] == opened["id"] and listing[0]["phase"] == "playing", listing
    assert listing[0]["positionMs"] >= (args.seconds - 3) * 1000, listing
    api(control, {"action": "pause"}, remote)
    wait(paused, 5)
    elapsed = time.monotonic() - began
    assert elapsed < 5 and len(loads) == 1
    assert len(segments) >= args.seconds // 4
    item = "items/" + str(library[0]["id"])
    until(lambda: (api(item, token=remote)["positionMs"] or 0) >= (args.seconds - 3) * 1000)
    assert not api(item, token=other)["positionMs"]
    if args.queue:
        finish.set()
        api(control, {"action": "play"}, remote)
        wait(second)
        def advanced():
            current = api("me/cast", token=remote)[0]
            return current["phase"] == "playing" and current["item"] == library[1]["id"] and current["id"] == opened["id"]
        until(advanced)
        assert api(item, token=remote)["watched"]
        assert not api(item, token=other)["watched"]
        print("PASS: queue advanced with English audio, 500 ms delay and Swedish embedded text")
    dev = next(d for d in api("me/devices", token=remote) if d[1] == "phone")
    revoked.set()
    api("me/devices/" + str(dev[0]), token=remote, method="DELETE", status=204)
    part(loads[-1], "low-0.ts", 404)
    api("me/cast", token=owner, status=401)
    until(lambda: api("me/cast", token=remote)[0]["phase"] == "stopped")
    print(f"PASS: {len(segments)} segments, 1 LOAD before rejoin, rejoined and paused in {elapsed:.3f}s, revoked")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary")
    parser.add_argument("address")
    parser.add_argument("--queue", action="store_true")
    parser.add_argument("--seconds", type=int, default=12)
    args = parser.parse_args()
    address = ipaddress.IPv4Address(args.address)
    assert address.is_private and not address.is_loopback and args.seconds >= 8
    with tempfile.TemporaryDirectory() as work:
        root = Path(work)
        films = root / "films"
        films.mkdir()
        make_film(films, args.seconds + 25)
        if args.queue:
            make_film(films, 24, True)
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
        process = subprocess.Popen([*binary, "serve", "--bind", host, "--allow-lan"])
        try:
            test(root, args, host)
        finally:
            process.terminate()
            process.wait(timeout=10)


if __name__ == "__main__":
    main()
