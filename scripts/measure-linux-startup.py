"""Time fresh Kinora processes through a painted empty home page on Linux.

Requires xvfb-run, dbus-run-session and Python psutil.
Use one embedded build, or two binaries built with the same profile for comparison.
"""
import argparse
from contextlib import ExitStack, nullcontext
import math
import mmap
import os
from pathlib import Path
import signal
import struct
from statistics import median
import subprocess
import sys
import tempfile
import time

import psutil


def painted(frame):
    # Fixed 1440x960 Xvfb display, centred 1360x860 window, default scale.
    # Require both empty history headings AND the orange Open file
    # button. A mapped window, splash or skeleton is not a finished load.
    # Xvfb's -fbdir stores an XWD header, colour table and frame in shared
    # memory. Read a few pixels in place instead of capturing the screen.
    h = struct.unpack_from(">25I", frame)
    if h[1:6] != (7, 2, 24, 1440, 960) or h[7] != 0 or h[11] != 32 or h[14:17] != (0xff0000, 0xff00, 0xff):
        raise RuntimeError("Expected a 1440x960 little-endian 24-bit Xvfb display")
    offset, stride = h[0] + h[19] * 12, h[12]

    def light_text(y):
        count = 0
        for line in range(y, y + 31):
            start = offset + line * stride + 755 * 4
            row = frame[start:start + 170 * 4]
            count += sum(min(pixel) > 130 for pixel in zip(row[0::4], row[1::4], row[2::4]))
            if count > 100:
                return True
        return False

    button = offset + 128 * stride + 1251 * 4
    red, blue = frame[button + 2], frame[button]
    return red > 165 and red - blue > 57 and light_text(341) and light_text(678)


def memory_mib(pid):
    # Proportional set size shares the cost of library mappings between
    # the main process and WebKit. Fail on missing permission, not a low sum.
    root = psutil.Process(pid)
    total = 0
    for process in [root, *root.children(recursive=True)]:
        try:
            total += process.memory_full_info().pss
        except psutil.NoSuchProcess:
            continue
    return total / (1024 * 1024)


def measure(binary, frame, profile=None, system_cache=None):
    # Xvfb can still be repainting the root window when wait() returns.
    deadline = time.monotonic() + 5
    while painted(frame):
        if time.monotonic() >= deadline:
            raise RuntimeError("The previous window did not close")
        time.sleep(0.05)
    with (nullcontext(profile) if profile else tempfile.TemporaryDirectory()) as home:
        env = dict(os.environ, HOME=home, XDG_CONFIG_HOME=home + "/config",
                   XDG_DATA_HOME=home + "/data", XDG_CACHE_HOME=home + "/cache",
                   XDG_STATE_HOME=home + "/state", XDG_RUNTIME_DIR=home,
                   KINORA_DATA_DIR=home + "/db", GDK_BACKEND="x11",
                   XDG_SESSION_TYPE="x11", GDK_SCALE="1", GDK_DPI_SCALE="1",
                   GSETTINGS_BACKEND="memory", WEBKIT_DISABLE_DMABUF_RENDERER="1",
                   LIBGL_ALWAYS_SOFTWARE="1")
        if system_cache:
            # A user can install Kinora on a desktop where other apps
            # have already enumerated fonts and GStreamer plugins. Share
            # only those two caches, never the WebKit or Kinora data.
            for name in ("fontconfig", "gstreamer-1.0"):
                cache = Path(env["XDG_CACHE_HOME"]) / name
                cache.parent.mkdir(parents=True, exist_ok=True)
                target = Path(system_cache) / name
                target.mkdir(exist_ok=True)
                cache.symlink_to(target, target_is_directory=True)
        env.pop("WAYLAND_DISPLAY", None)
        start = time.monotonic()
        app = subprocess.Popen([binary], env=env, start_new_session=True)
        try:
            while not painted(frame):
                if app.poll() is not None:
                    raise RuntimeError(f"{binary} exited with {app.returncode}")
                if time.monotonic() - start > 30:
                    raise TimeoutError("Check window dimensions, font scale and home layout")
                time.sleep(0.05)
            ready = time.monotonic() - start
            time.sleep(1)
            if app.poll() is not None or not painted(frame):
                raise RuntimeError(f"{binary} did not stay open")
            return ready * 1000, memory_mib(app.pid)
        finally:
            if app.poll() is None:
                os.killpg(app.pid, signal.SIGTERM)
                try:
                    app.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    os.killpg(app.pid, signal.SIGKILL)
                    app.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("builds", type=Path, nargs="+")
    parser.add_argument("--runs", type=int, default=10)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--system-cache", action="store_true",
                      help="Fresh Kinora profiles, reusing only temporary fontconfig and GStreamer caches")
    mode.add_argument("--returning", action="store_true",
                      help="Reuse the disposable profile but restart the process each time")
    parser.add_argument("--frame", type=Path, help=argparse.SUPPRESS)
    args = parser.parse_args()
    binaries = [path.resolve() for path in args.builds]
    if args.runs < 1 or len(set(binaries)) != len(binaries) or not all(p.is_file() for p in binaries):
        parser.error("Provide unique build paths and a positive run count")
    if not args.frame:
        # Never inspect the user's desktop. Start a private display and bus.
        with tempfile.TemporaryDirectory() as tmp:
            subprocess.run(["xvfb-run", "-a", "-s", f"-screen 0 1440x960x24 -noreset -nolisten tcp -fbdir {tmp}",
                            "dbus-run-session", "--", sys.executable, __file__,
                            "--frame", Path(tmp) / "Xvfb_screen0", *sys.argv[1:]], check=True)
        return
    with args.frame.open("rb") as file, mmap.mmap(file.fileno(), 0, access=mmap.ACCESS_READ) as frame:
        with ExitStack() as stack:
            profiles = {path: stack.enter_context(tempfile.TemporaryDirectory()) if args.returning else None
                        for path in binaries}
            cache = stack.enter_context(tempfile.TemporaryDirectory()) if args.system_cache else None
            compare(binaries, args.runs, frame, profiles, cache)


def compare(binaries, runs, frame, profiles, cache):
    results = {path: [] for path in binaries}
    for path in binaries:
        measure(path, frame, profiles[path], cache)
    for i in range(runs):
        for path in (reversed(binaries) if i % 2 else binaries):
            sample = measure(path, frame, profiles[path], cache)
            results[path].append(sample)
            print(path, i + 1, *sample, flush=True)
    for path, samples in results.items():
        print(path)
        slow = sum(ms >= 2000 for ms, _ in samples)
        print(f"  Home at or above 2 seconds: {slow}/{len(samples)}")
        for label, series in zip(("Home (ms)", "Process tree PSS (MiB)"), zip(*samples)):
            p95 = sorted(series)[math.ceil(len(series) * 0.95) - 1]
            print(f"  {label} median {median(series):.2f}, p95 {p95:.2f}")


if __name__ == "__main__":
    main()
