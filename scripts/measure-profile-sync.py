"""Measure committed progress between two authenticated HTTP clients on loopback.

Pass a kinora-server executable. Reconnect starts with the first request
after an offline interval. No app rendering or external services are timed.
"""
import concurrent.futures
import json
from pathlib import Path
import secrets
import socket
import statistics
import subprocess
import sys
import tempfile
import time
import urllib.request


def request(path, token=None, data=None):
    req = urllib.request.Request(base + path, headers={"Content-Type": "application/json"})
    if token:
        req.add_header("Authorization", "Bearer " + token)
    with urllib.request.urlopen(req, json.dumps(data).encode() if data is not None else None,
                                timeout=6) as response:
        return json.load(response)


def exercise():
    def login(device):
        return request("auth/login", data={"name": "Viewer", "password": password, "client": device})["token"]

    sender, receiver = login("tv"), login("phone")
    previous = []
    with concurrent.futures.ThreadPoolExecutor(1) as pool:
        for offline in [False, True]:
            times = []
            cursor = request("me/catalogue/changes/0", receiver)
            for i in range(20):
                point = {"location": "kinora-stream://v1/org.kinora.open-streams/series/tt1234567/1/1",
                         "positionMs": 1740000 + (20 * int(offline) + i) * 1000, "durationMs": 3600000,
                         "updatedAt": int(time.time()), "completed": False}
                if not offline:
                    notification = pool.submit(request, f"me/catalogue/changes/{cursor}", receiver)
                    time.sleep(.025)
                    assert not notification.done()
                start = time.monotonic()
                assert request("me/catalogue/exchange", sender, {"points": [point], "base": previous}) == [point]
                if offline:
                    # No receiver connection during the write. Rejoin using
                    # the same initial handshake as a foregrounded app.
                    start = time.monotonic()
                    new = request("me/catalogue/changes/0", receiver)
                else:
                    new = notification.result()
                assert new != cursor
                cursor = new
                assert request("me/catalogue/exchange", receiver, {"points": [], "base": []}) == [point]
                times.append(round(1000 * (time.monotonic() - start), 1))
                previous = [point]
            print("reconnect" if offline else "connected", times, "median", statistics.median(times),
                  "p95", sorted(times)[18], "ms")
            assert sorted(times)[18] < (5000 if offline else 3000)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work:
        binary = [str(Path(sys.argv[1]).resolve()), "--data-dir", work]
        password = secrets.token_hex(18)
        subprocess.run([*binary, "add-user", "Viewer", "--admin", "--password-stdin"],
                       check=True, input=password + "\n", text=True)
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        base = f"http://127.0.0.1:{port}/api/"
        app = subprocess.Popen([*binary, "serve", "--bind", f"127.0.0.1:{port}"])
        try:
            for _ in range(100):
                try:
                    request("health")
                    break
                except urllib.error.URLError:
                    time.sleep(.1)
            exercise()
        finally:
            app.terminate()
            app.wait(timeout=10)
