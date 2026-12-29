#!/usr/bin/env python3
"""Android -> simulated Cast -> Linux libmpv. Run only on an isolated test host."""
import argparse
import os
from pathlib import Path
import runpy
import secrets
import socket
import ssl
import subprocess
import tempfile
import threading
import time
from urllib.parse import urlparse

cast = runpy.run_path(str(Path(__file__).with_name("test-owned-cast.py")))
request, until, send, receive, ffmpeg = (cast[k] for k in ("request", "until", "send", "receive", "ffmpeg"))


def fixture(root):
    # Few frames per second keep six long-timeline tests practical in CI.
    sub = root / "sv.srt"
    sub.write_text("1\n00:11:59,000 --> 00:12:04,000\nSvenska 12\n\n"
                   "2\n00:28:59,000 --> 00:29:04,000\nSvenska 29\n")
    first = root / "source.mkv"
    ffmpeg("-f", "lavfi", "-i", "color=c=red:s=192x108:r=4:d=3600",
           "-f", "lavfi", "-i", "sine=f=600:r=8000:d=3600", "-i", str(sub),
           "-vf", "drawbox=color=lime:t=fill:enable='between(t,719,723)',drawbox=color=blue:t=fill:enable='between(t,1739,1743)'",
           "-c:v", "libx264", "-threads", "2", "-preset", "ultrafast", "-g", "8",
           "-pix_fmt", "yuv422p", "-c:a", "flac", "-c:s", "srt",
           "-metadata:s:a:0", "language=eng", "-metadata:s:s:0", "language=swe", str(first))
    ffmpeg("-i", str(first), "-map", "0", "-c", "copy", "-metadata", "title=Offline",
           str(root / "offline.mkv"))
    cast["make_film"](root, 12, None, True)
    movies = root / "movies"
    movies.mkdir()
    for episode in range(1, 4):
        os.link(first, movies / f"Transfer {episode} (2026).mkv")


def receiver(listener, context, host, away, finished, errors, urls):
    try:
        with context.wrap_socket(listener.accept()[0], server_side=True) as conn:
            conn.settimeout(45)
            url = None
            state, position = "IDLE", 0
            offline = None
            while True:
                ns, msg = receive(conn)
                kind = msg["type"]
                if ns.endswith(".connection"):
                    continue
                if ns.endswith(".heartbeat"):
                    send(conn, ns, {"type": "PONG"})
                    continue
                if ns.endswith(".receiver"):
                    app = {"appId": "CC1AD845", "transportId": "test-tv"}
                    send(conn, ns, {"type": "RECEIVER_STATUS", "status": {"applications": [app]}})
                    continue
                if kind == "STOP":
                    return
                if kind == "LOAD":
                    assert url is None and not msg["autoplay"] and abs(msg["currentTime"] - 720) < 1
                    url = urlparse(msg["media"]["contentId"])
                    assert url.netloc == host
                    urls.append(url.path)
                    position, state = 720, "PAUSED"
                    check_scene(host, url, 12, 1)
                elif kind == "PLAY":
                    state = "PLAYING"
                elif kind == "GET_STATUS":
                    if away.is_set() and offline is None:
                        # Keep Cast control online but suspend all media delivery.
                        state, offline = "BUFFERING", time.monotonic()
                    if state == "BUFFERING" and time.monotonic() - offline >= 5:
                        start = time.monotonic()
                        check_scene(host, url, 29, 2)
                        assert time.monotonic() - start < 10
                        position, state = 1740, "PLAYING"
                    elif state == "PLAYING" and offline is None:
                        position += .25
                else:
                    raise AssertionError(kind)
                status = {"mediaSessionId": 1, "currentTime": position, "playerState": state,
                          "media": {"contentId": url.geturl()}}
                send(conn, ns, {"type": "MEDIA_STATUS", "requestId": msg.get("requestId", 0), "status": [status]})
    except Exception as error:
        errors.append(error)
    finally:
        finished.set()


def check_scene(host, url, minute, channel):
    part = url.path.rsplit("/", 1)[0] + "/"
    segment = minute * 15
    data = request(host, part + f"low-{segment}.ts", raw=True)
    pixel = ffmpeg("-i", "pipe:0", "-frames:v", "1", "-vf", "scale=1:1", "-pix_fmt", "rgb24",
                   "-f", "rawvideo", "-", data=data)
    assert pixel[channel] > 190 and sum(pixel) - pixel[channel] < 55, pixel
    cues = request(host, part + f"text-{segment}.vtt", raw=True)
    assert f"Svenska {minute}".encode() in cues, cues[:200]


def test(args, root, port, password):
    host = f"{args.address}:{port}"

    def api(path, *a, **kw):
        return request(host, "/api/" + path, *a, **kw)

    def alive():
        try:
            return api("health")
        except OSError:
            return None

    until(alive)
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(root / "cert.pem", root / "key.pem")

    def login(user, device):
        return api("auth/login", {"name": user, "password": password, "client": device})["token"]

    clients = [login(user, "Linux") for user in ["Alpha", "Beta"]]
    library = sorted(api("items/query", {"kinds": ["movie"]}, clients[0]), key=lambda item: item["title"])
    assert len(library) == 3
    with socket.create_server((args.address, 8009)) as listener:
        listener.settimeout(120)
        for profile, user in enumerate(["Alpha", "Beta"]):
            linux, other = clients[profile], clients[1 - profile]
            for episode, item in enumerate(library, 1):
                path = "items/" + str(item["id"])
                assert not api(path, token=linux)["watched"]
                before = api(path, token=other)["playCount"]
                away, finished = threading.Event(), threading.Event()
                errors, urls = [], []
                threading.Thread(target=receiver, daemon=True,
                                 args=(listener, context, host, away, finished, errors, urls)).start()
                if args.android:
                    env = dict(os.environ, KINORA_PHONE=user, KINORA_PASSWORD=password,
                               KINORA_ITEM=str(item["id"]), KINORA_RECEIVER=args.address,
                               KINORA_ADDRESS=f"http://127.0.0.1:{port}")
                    subprocess.run(["node", "scripts/android-app-test.mjs", "kinora.apk", "screenshots"],
                                   env=env, check=True, timeout=160)
                else:
                    phone = login(user, "test sender")
                    api("me/catalogue/profile", {"extended": True, "progress": {"points": [], "base": []},
                         "entries": [{"revision": 1, "value": {"kind": "languages", "audio": ["eng"],
                                      "subtitles": ["swe"], "autoSelect": True}}]}, phone)
                    api("me/cast", {"item": item["id"], "target": {"receiver": args.address,
                        "durationMs": 3600000, "audio": 1, "subtitle": 2}, "language": "sv",
                        "audioLanguage": "en", "positionMs": 720000, "paused": False}, phone)
                def current():
                    if errors:
                        raise errors[0]
                    return api("me/cast", token=linux)[0]
                until(lambda: current()["phase"] == "playing", 30)
                away.set()
                until(lambda: current()["positionMs"] == 1740000, 25)
                control = "me/cast/" + current()["id"]
                api(control, {"action": "stop"}, linux)
                until(lambda: current()["phase"] == "stopped")
                assert finished.wait(5) and not errors, errors
                # Session expiry invalidates the receiver URL. Resume using
                # another file for the same cut, never the temporary address.
                request(host, urls[0], status=404, raw=True)
                pos = api(path, token=linux)["positionMs"]
                assert pos == 1740000, pos
                profile_state = api("me/catalogue/profile", {"extended": True, "entries": [],
                                    "progress": {"points": [], "base": []}}, linux)
                language = next(e["value"] for e in profile_state["entries"] if e["value"]["kind"] == "languages")
                assert language["audio"][0] in ("eng", "en") and language["subtitles"][0] in ("swe", "sv")
                env = dict(os.environ, KINORA_POSITION_MS=str(pos), KINORA_RESUME_FILE=str(root / "offline.mkv"),
                           KINORA_AUDIO=language["audio"][0], KINORA_SUBTITLE=language["subtitles"][0],
                           KINORA_NEXT_FILE=str(root / "Second (2026).mkv"))
                result = subprocess.run([args.player, "--ignored", "--exact", "continue_on_linux"],
                                        env=env, timeout=75, stdout=subprocess.PIPE, text=True)
                assert result.returncode == 0 and "1 passed" in result.stdout, result.stdout
                api(path + "/progress", {"positionMs": 3600000, "durationMs": 3600000,
                                        "finished": True}, linux, 204)
                done = api(path, token=linux)
                assert done["watched"] and done["playCount"] == 1 and not done["positionMs"]
                assert api(path, token=other)["playCount"] == before
                print("PASS", user, episode, "12:00 -> Cast -> outage -> revoked URL -> 29:00 -> next", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary")
    parser.add_argument("player")
    parser.add_argument("address")
    parser.add_argument("--android", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as work:
        root = Path(work)
        fixture(root)
        subprocess.run(["openssl", "req", "-x509", "-nodes", "-newkey", "rsa:2048", "-days", "1",
                        "-subj", "/CN=test", "-keyout", "key.pem", "-out", "cert.pem"],
                       cwd=root, check=True, stderr=subprocess.PIPE)
        binary = [args.binary, "--data-dir", str(root / "server")]
        password = secrets.token_hex(18)
        for name in ["Alpha", "Beta"]:
            subprocess.run([*binary, "add-user", name, "--admin", "--password-stdin"],
                           check=True, input=password + "\n", text=True)
        subprocess.run([*binary, "add-library", "Films", "--kind", "movies", str(root / "movies")], check=True)
        subprocess.run([*binary, "scan", "Films", "--no-thumbnails"], check=True)
        with socket.socket() as sock:
            sock.bind((args.address, 0))
            port = sock.getsockname()[1]
        if args.android:
            subprocess.run(["adb", "reverse", f"tcp:{port}", f"tcp:{port}"], check=True)
        bind = "0.0.0.0" if args.android else args.address
        process = subprocess.Popen([*binary, "serve", "--bind", f"{bind}:{port}", "--allow-lan"])
        try:
            test(args, root, port, password)
        finally:
            process.terminate()
            process.wait(timeout=10)
            if args.android:
                subprocess.run(["adb", "reverse", "--remove", f"tcp:{port}"], check=True)


if __name__ == "__main__":
    main()
