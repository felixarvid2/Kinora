// The content security policy of a release build: the interface may load
// images only from the providers it names, may not fetch other hosts and may
// not evaluate strings as code, and an installed stream plugin runs all the same. Vite's dev server (used by library.mjs) sends
// no CSP, so this runs against an app built with the frontend embedded:
//   npm run build && cargo build -p kinora --features tauri/custom-protocol
// See e2e/README.md.
import { spawn } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const APP = process.env.KINORA_APP ?? new URL("../target/debug/kinora", import.meta.url).pathname;
const fail = (m) => { console.error("FAIL:", m); process.exitCode = 1; };
const base = "http://127.0.0.1:4444";
const req = async (method, path, body) => {
  const r = await fetch(base + path, { method, headers: { "content-type": "application/json" }, body: body && JSON.stringify(body) });
  const j = await r.json();
  if (j.value && j.value.error) throw new Error(`${path}: ${j.value.error} ${j.value.message}`);
  return j.value;
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// A real image on a host the policy does not name, as a plugin's poster URL could be.
const dir = mkdtempSync(join(tmpdir(), "kinora-csp-"));
const PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
writeFileSync(join(dir, "poster.png"), Buffer.from(PNG, "base64"));
writeFileSync(join(dir, "script.js"), "void 0;");
const web = spawn("python3", ["-m", "http.server", "18690", "--bind", "127.0.0.1", "--directory", dir], { stdio: "ignore" });
const url = "http://127.0.0.1:18690/poster.png";
const results = {};
let sid;
try {
  for (let i = 0; i < 20 && results.served !== 200; i++) {
    await sleep(250);
    results.served = await fetch(url).then((r) => r.status, () => 0);
  }
  sid = (await req("POST", "/session", { capabilities: { alwaysMatch: { "tauri:options": { application: APP } } } })).sessionId;
  const exec = (script, args = []) => req("POST", `/session/${sid}/execute/async`, { script, args });
  await sleep(2500);
  const image = (src) => exec(`const done = arguments[arguments.length-1]; const img = new Image(); img.onload = () => done("loaded"); img.onerror = () => done("refused"); img.src = arguments[0]; setTimeout(() => done("timeout"), 5000);`, [src]);
  results.policy = await exec(`arguments[0](document.querySelector('meta[http-equiv="Content-Security-Policy"]')?.content ?? null)`);
  results.otherHost = await image(url);
  results.dataUrl = await image(`data:image/png;base64,${PNG}`);
  results.fetchOther = await exec(`const done = arguments[arguments.length-1]; fetch(arguments[0]).then(() => done("fetched"), () => done("refused"))`, [url]);
  // Open Streams comes with the app; its script is let in from the app alone.
  results.plugin = await exec(`const done = arguments[arguments.length-1];
    const script = (id) => new Promise((ok) => {
      const e = document.createElement("script");
      e.onload = () => ok(typeof window.__kinoraStreamPlugins?.[id]);
      e.onerror = () => ok("refused");
      e.src = window.__TAURI_INTERNALS__.convertFileSrc(id, "kinora-plugin");
      document.head.append(e);
    });
    (async () => {
      const id = "org.kinora.open-streams";
      const before = await script(id);
      await window.__TAURI_INTERNALS__.invoke("install_bundled_plugin");
      return { before, after: await script(id) };
    })().then(done, (e) => done(JSON.stringify(e)));`);
  await exec(`location.hash = "#/streams"; setTimeout(arguments[0], 3000)`);
  results.streams = await exec(`arguments[0](document.body.innerText.includes("Running inside Kinora"))`);
  results.otherScript = await exec(`const done = arguments[arguments.length-1]; const e = document.createElement("script"); e.onload = () => done("loaded"); e.onerror = () => done("refused"); e.src = arguments[0]; document.head.append(e);`, [url.replace("poster.png", "script.js")]);
  results.evalString = await exec(`try { eval("1 + 1"); arguments[0]("evaluated") } catch (e) { arguments[0]("refused") }`);
} catch (e) {
  results.error = String(e);
} finally {
  if (sid) await req("DELETE", `/session/${sid}`).catch(() => {});
  web.kill();
}
console.log(JSON.stringify(results, null, 1));
if (results.error) fail(results.error);
if (results.served !== 200) fail("the test image server did not answer");
if (results.dataUrl !== "loaded") fail("a data: image did not load, so the check below proves nothing");
if (results.otherHost !== "refused") fail(`an image from a host outside the policy was ${results.otherHost}`);
if (results.fetchOther !== "refused") fail(`a fetch to a host outside the policy was ${results.fetchOther}`);
if (results.evalString !== "refused") fail(`eval of a string was ${results.evalString}`);
if (results.plugin?.before !== "refused") fail(`the script of a plugin that is not installed was ${results.plugin?.before ?? results.plugin}`);
if (results.plugin?.after !== "function") fail(`the script of an installed plugin was ${results.plugin?.after ?? results.plugin}`);
if (!results.streams) fail("Open Streams does not run on the Streams page");
if (results.otherScript !== "refused") fail(`a script from a host outside the policy was ${results.otherScript}`);
