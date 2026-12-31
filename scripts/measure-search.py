"""Measure input to a painted, clickable stream result. Run at repository root.

Builds a disposable preview with the browser mock provider set to a synthetic
catalogue. Each uncached search performs a catalog request via Playwright
with 200ms simulated latency. Cache samples must make no such request.
"""
import json
from contextlib import ExitStack
from pathlib import Path
import runpy
import statistics
import subprocess
import sys
import tempfile
import time

from playwright.sync_api import sync_playwright

plugin = """
var KinoraOpenStreamsPlugin = { create: () => ({
  manifest: () => ({ id: "org.kinora.open-streams", name: "Open Streams", version: "1.0", types: ["movie"], resources: ["catalog"],
    catalogs: [{ type: "movie", id: "movies-popular", name: "Popular Movies", extra: [{name:"search"}] }] }),
  catalog: async (_, id, q) => (await fetch("/fixture/" + encodeURIComponent(q))).json(),
  meta: async () => ({}), streams: async () => ({ streams: [] }), listSources: () => ({ sources: [] }),
}) };"""
seed = 'setMockStreamPlugin({id:"org.kinora.open-streams",name:"Open Streams",version:"1.0"},' + json.dumps(plugin) + ');'
build = """
import { build } from "vite";
await build({ logLevel: "error", build:{outDir:process.argv[1]}, plugins:[{
  name:"test-catalogue",enforce:"pre",transform(code,id) {
    if (id.endsWith("/src/services/mockPlugins.ts")) return code + "\\n" + process.argv[2];
  }
}] });
"""
requests = []


def catalogue(route):
    title = route.request.url.split("/")[-1]
    requests.append(title)
    time.sleep(.2)
    route.fulfill(json={"metas": [{"type": "movie", "id": "ia:" + title, "name": title}]})


def measure(q):
    return page.evaluate("""q => new Promise((resolve,reject) => {
        const input = document.querySelector('input[type="search"]');
        const timer = setTimeout(()=>reject(new Error(document.body.innerText.slice(0,250))),5000);
        const start = performance.now();
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value").set.call(input,q);
        input.dispatchEvent(new Event("input",{bubbles:true}));
        function frame() {
            const b = document.querySelector('button[aria-label="Open '+q+'"]');
            if (!b || b.disabled || !b.getClientRects().length) return requestAnimationFrame(frame);
            requestAnimationFrame(()=>{clearTimeout(timer);resolve(Math.round(performance.now()-start))});
        }
        requestAnimationFrame(frame);
    })""", q)


with ExitStack() as stack:
    root = Path(stack.enter_context(tempfile.TemporaryDirectory()))
    subprocess.run(["node", "--input-type=module", "-e", build, str(root), seed], check=True)
    base = runpy.run_path("scripts/measure-home.py")["serve"](stack, root)
    pw = stack.enter_context(sync_playwright())
    browser = pw.chromium.launch(executable_path=sys.argv[1])
    stack.callback(browser.close)
    page = browser.new_page()
    page.route("https://**", lambda r: r.abort())
    page.route("**/fixture/**", catalogue)
    page.goto(base)
    page.get_by_text("Nothing in progress", exact=True).wait_for()
    measure("Warm")
    for mode, budget in [("online", 1500), ("cached", 300)]:
        before = len(requests)
        times = [measure(f"Film{i}") for i in range(20)]
        print(mode, times, "median", statistics.median(times), "p95", sorted(times)[18])
        assert len(requests) - before == (20 if mode == "online" else 0)
        assert sorted(times)[18] < budget
