"""Compare built Kinora home pages using Python Playwright and local Chromium.

Example: python3 scripts/measure-home.py /tmp/before/dist dist --runs 20
Each sample starts with a fresh browser context, not a native application
restart. The server serves only the given build directory on loopback.
"""
import argparse
from contextlib import ExitStack
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import math
from pathlib import Path
from statistics import median
import threading

from playwright.sync_api import sync_playwright


class Static(SimpleHTTPRequestHandler):
    def log_message(self, *_):
        pass


def serve(stack, folder):
    if not (folder / "index.html").is_file():
        raise ValueError(f"No frontend build in {folder}")
    handler = partial(Static, directory=str(folder.resolve()))
    host = stack.enter_context(ThreadingHTTPServer(("127.0.0.1", 0), handler))
    threading.Thread(target=host.serve_forever, daemon=True).start()
    stack.callback(host.shutdown)
    return f"http://127.0.0.1:{host.server_port}/"


def measure(browser, url):
    with browser.new_context(viewport={"width": 390, "height": 844}) as ctx:
        page = ctx.new_page()
        # Wait until the mock backend has returned a history result, then
        # wait two frames to allow the browser to present the home screen.
        page.add_init_script("""
        window.homeReady = new Promise((resolve, reject) => {
          const timer = setTimeout(() => reject(new Error("No home result")), 15000);
          const observer = new MutationObserver(() => {
            if (!document.body?.textContent.includes("Nothing in progress")) return;
            observer.disconnect();
            clearTimeout(timer);
            requestAnimationFrame(() => requestAnimationFrame(() => resolve(performance.now())));
          });
          observer.observe(document, {subtree: true, childList: true});
        });
        """)
        cdp = ctx.new_cdp_session(page)
        cdp.send("Performance.enable")
        page.goto(url)
        ready = page.evaluate("window.homeReady")
        size = page.evaluate("""performance.getEntriesByType("resource")
          .filter(e => e.name.endsWith(".js")).reduce((n, e) => n + e.decodedBodySize, 0)""")
        cdp.send("HeapProfiler.collectGarbage")
        values = {m["name"]: m["value"] for m in cdp.send("Performance.getMetrics")["metrics"]}
        return ready, size, values["JSHeapUsedSize"], 1000 * values["ScriptDuration"]


def run():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("builds", type=Path, nargs="+")
    cli.add_argument("--runs", type=int, default=20)
    cli.add_argument("--chromium", help="Path to a local Chromium executable")
    args = cli.parse_args()
    if args.runs < 1:
        cli.error("--runs must be positive")
    results = {folder: [] for folder in args.builds}
    with ExitStack() as stack:
        urls = {folder: serve(stack, folder) for folder in results}
        pw = stack.enter_context(sync_playwright())
        browser = pw.chromium.launch(headless=True, executable_path=args.chromium)
        stack.callback(browser.close)
        print(f"Chromium {browser.version} · {args.runs} runs per build")
        # Warm the local file cache for both and alternate the run order.
        for url in urls.values():
            measure(browser, url)
        for index in range(args.runs):
            order = list(results)
            if index % 2:
                order.reverse()
            for folder in order:
                sample = measure(browser, urls[folder])
                results[folder].append(sample)
                print(folder, index + 1, *sample, flush=True)
    for folder, samples in results.items():
        print(folder)
        for label, series in zip(("Home (ms)", "JS (bytes)", "Heap (bytes)", "Script (ms)"), zip(*samples)):
            p95 = sorted(series)[math.ceil(len(series) * 0.95) - 1]
            print(f"  {label} median {median(series):.2f}, p95 {p95:.2f}")


if __name__ == "__main__":
    run()
