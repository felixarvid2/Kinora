// Embedded video under X11 (Linux): with "Embedded" chosen in the settings,
// the video shows on the Now playing page, in a native window that follows
// the page's video area. WebDriver screenshots show only the webview (where
// the area is a black box), so the test grabs the X display itself and
// compares the two: where the video window is shown they differ (mpv's
// picture), and where it is hidden (another page, a menu open) they match.
// Run under xvfb-run with tauri-driver, as library.mjs; needs ImageMagick.
import { execFileSync } from "node:child_process";
import fs from "node:fs";

const E = process.argv[2];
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
const s = await req("POST", "/session", { capabilities: { alwaysMatch: { "tauri:options": { application: APP } } } });
const S = (p) => `/session/${s.sessionId}${p}`;
const exec = (script, args = []) => req("POST", S("/execute/async"), { script, args });
const invoke = (cmd, a) => exec(`const done = arguments[arguments.length-1]; window.__TAURI_INTERNALS__.invoke(arguments[0], arguments[1]).then(v => done({ok: v}), e => done({err: e}))`, [cmd, a]);
const go = async (hash) => { await exec(`location.hash = arguments[0]; arguments[1]()`, [hash]); await sleep(1500); };

// xvfb-run's display and the authority file it made for it.
const xvfb = execFileSync("pgrep", ["-a", "Xvfb"]).toString();
const display = xvfb.match(/Xvfb (:\d+)/)[1];
const auth = xvfb.match(/-auth (\S+)/)?.[1];
const grab = (file) => execFileSync("import", ["-display", display, "-window", "root", file], { env: { ...process.env, ...(auth && { XAUTHORITY: auth }) } });
const im = (args) => execFileSync("convert", args).toString().trim();
/** Fraction of pixels that differ by more than 15 % between two images. */
const differ = (a, b) => {
  const [w, h] = im([a, "-format", "%w %h", "info:"]).split(" ").map(Number);
  try {
    execFileSync("compare", ["-metric", "AE", "-fuzz", "15%", a, b, "null:"], { stdio: ["ignore", "ignore", "pipe"] });
    return 0;
  } catch (e) {
    return Number(String(e.stderr).trim().split(" ")[0]) / (w * h);
  }
};

/** The video area as the X display shows it and as the webview draws it. */
async function look(name) {
  const area = await exec(`const el = document.querySelector("[data-video-area]"); const r = el && el.getBoundingClientRect();
    arguments[0](r ? { x: r.left, y: r.top, w: r.width, h: r.height, dpr: devicePixelRatio } : null)`);
  if (!area) return null;
  const win = await req("GET", S("/window/rect"));
  const web = Buffer.from(await req("GET", S("/screenshot")), "base64");
  fs.writeFileSync(`${E}/${name}-web.png`, web);
  grab(`${E}/${name}-root.png`);
  // Inset a little, past the rounded corners.
  const k = area.dpr;
  const g = (ox, oy) => `${Math.round((area.w - 16) * k)}x${Math.round((area.h - 16) * k)}+${Math.round(ox + (area.x + 8) * k)}+${Math.round(oy + (area.y + 8) * k)}`;
  im([`${E}/${name}-web.png`, "-crop", g(0, 0), "+repage", `${E}/${name}-web-area.png`]);
  im([`${E}/${name}-root.png`, "-crop", g(win.x, win.y), "+repage", `${E}/${name}-root-area.png`]);
  const spread = Number(im([`${E}/${name}-root-area.png`, "-colorspace", "gray", "-format", "%[fx:standard_deviation]", "info:"]));
  return { differ: differ(`${E}/${name}-web-area.png`, `${E}/${name}-root-area.png`), spread };
}

const results = {};
try {
  await sleep(2500);
  results.available = (await invoke("video_area_available", {})).ok;
  const settings = (await invoke("get_settings", {})).ok;
  settings.playback.video_surface = "embedded";
  results.saved = (await invoke("save_settings", { settings })).err ?? "ok";
  // The page reads the settings at start.
  await exec(`location.reload(); arguments[0]()`);
  await sleep(3000);
  const clip = `${E}/embedded.mkv`;
  execFileSync("ffmpeg", ["-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=1280x720:rate=24:duration=60",
    "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", clip]);
  results.opened = (await invoke("player_open", { location: clip, resume: false })).err ?? "ok";
  await go("#/player");
  await sleep(2000);
  results.playing = await look("playing");
  // A menu over the page hides the video window, which would cover it.
  await exec(`document.querySelector('button[aria-label="Playback speed"]').click(); arguments[0]()`);
  await sleep(800);
  results.menuOpen = await exec(`arguments[0](!!document.querySelector('[role="dialog"]'))`);
  results.withMenu = await look("menu");
  await exec(`document.querySelector('button[aria-label="Playback speed"]').click(); arguments[0]()`);
  await sleep(800);
  results.menuClosed = await look("menu-closed");
  // Another page: no video area, and the window is hidden.
  await go("#/settings");
  grab(`${E}/settings-root.png`);
  fs.writeFileSync(`${E}/settings-web.png`, Buffer.from(await req("GET", S("/screenshot")), "base64"));
  const win = await req("GET", S("/window/rect"));
  im([`${E}/settings-root.png`, "-crop", `${win.width}x${win.height}+${win.x}+${win.y}`, "+repage", `${E}/settings-root-win.png`]);
  im([`${E}/settings-web.png`, "-resize", `${win.width}x${win.height}!`, `${E}/settings-web-win.png`]);
  results.otherPage = differ(`${E}/settings-web-win.png`, `${E}/settings-root-win.png`);
  await go("#/player");
  await sleep(1000);
  results.back = await look("back");
  await invoke("player_command", { command: { type: "stop" } });
} catch (e) {
  fail(e.stack ?? String(e));
} finally {
  console.log(JSON.stringify(results, null, 1));
  await req("DELETE", S("")).catch(() => {});
}

const shown = (r) => r && r.differ > 0.5 && r.spread > 0.1;
const hidden = (r) => r && r.differ < 0.05;
if (results.available !== true) fail(`embedded video unavailable under X11: ${results.available}`);
if (results.saved !== "ok" || results.opened !== "ok") fail(`settings ${results.saved}, open ${results.opened}`);
if (!shown(results.playing)) fail(`no video in the area: ${JSON.stringify(results.playing)}`);
if (!results.menuOpen || !hidden(results.withMenu)) fail(`video not hidden under the menu: ${JSON.stringify(results.withMenu)}`);
if (!shown(results.menuClosed)) fail(`video not back after the menu: ${JSON.stringify(results.menuClosed)}`);
if (!(results.otherPage < 0.05)) fail(`video window over another page: ${results.otherPage}`);
if (!shown(results.back)) fail(`video not back on the page: ${JSON.stringify(results.back)}`);
console.log(process.exitCode ? "embedded: FAILED" : "embedded: ok");
