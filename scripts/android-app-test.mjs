// Installs Kinora on an Android device or emulator and uses it: asks for the
// files, makes libraries, watches a film, plays music with the app away, and
// so on. Every part runs even when one before it failed. On a television it is
// used with the keys of a remote control only.
//
//   node scripts/android-app-test.mjs <kinora.apk> <folder for screenshots>
//
// Needs adb with one device, ffmpeg, and Node 22 (WebSocket). The page is
// reached through the WebView's debugging port, which is open for release
// builds only on test devices ("userdebug", such as the emulator). A WebDAV
// server from scripts/webdav-test-server.sh is used when it runs.
import { execFileSync, spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { checkCastEncoder } from "./android-cast-test.mjs";
import { shareTorrent } from "./torrent-test-server.mjs";

const [apk, shots] = process.argv.slice(2).map((p) => resolve(p));
const PORT = 9334;
const APP = "app.kinora";
const SD = "/storage/emulated/0";
mkdirSync(shots, { recursive: true });

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const adb = (...args) => execFileSync("adb", args, { encoding: "utf8", maxBuffer: 1 << 28, timeout: 180_000 });
const shell = (command) => adb("shell", command).trim();
const quiet = (command) => spawnSync("adb", ["shell", command], { encoding: "utf8", maxBuffer: 1 << 28 }).stdout?.trim() ?? "";
function check(ok, what, got) {
  if (!ok) throw new Error(`${what}${got === undefined ? "" : `: ${JSON.stringify(got)}`}`);
  console.log(`  ok: ${what}`);
}
async function until(what, seconds, fn) {
  const start = Date.now();
  const end = start + seconds * 1000;
  let last;
  const seen = []; // What it was, when it changed, and how long the answers took.
  const note = (asked) => {
    const value = `${JSON.stringify(last)}`.slice(0, 200);
    const took = Date.now() - asked;
    if (value !== seen.at(-1)?.value || took > 1500) seen.push({ at: asked - start, took, value });
  };
  while (Date.now() < end) {
    const asked = Date.now();
    try {
      last = await fn();
      note(asked);
      if (last) {
        console.log(`  ok: ${what}`);
        return last;
      }
    } catch (e) {
      last = String(e);
      note(asked);
    }
    await sleep(400);
  }
  for (const { at, took, value } of seen.slice(0, 40)) console.log(`      at ${at} ms, answered in ${took} ms: ${value}`);
  throw new Error(`not within ${seconds} s: ${what} (last: ${JSON.stringify(last)?.slice(0, 600)})`);
}

/** The whole screen, with the video that the page alone does not have. */
function screen(name) {
  const png = execFileSync("adb", ["exec-out", "screencap", "-p"], { maxBuffer: 1 << 28 });
  const file = join(shots, `${name}.png`);
  writeFileSync(file, png);
  return file;
}
/** How much of a picture, its middle if nothing else is said, has pixels that fit. */
function share(file, fits, part = "iw/2:ih/2") {
  const raw = execFileSync(
    "ffmpeg",
    ["-v", "error", "-i", file, "-vf", `crop=${part},scale=160:90:flags=neighbor,format=rgb24`, "-f", "rawvideo", "-"],
    { maxBuffer: 1 << 28 },
  );
  let count = 0;
  for (let i = 0; i < raw.length; i += 3) if (fits(raw[i], raw[i + 1], raw[i + 2])) count++;
  return count / (raw.length / 3);
}
/**
 * The strong colours of the test film: Kinora's own page is dark, and
 * Android's messages are pale.
 */
const filmShare = (file, part) => share(file, (...p) => Math.max(...p) - Math.min(...p) > 100, part);
/** A PNG has its width and height at the same place always. */
function isUpright(file) {
  const png = readFileSync(file);
  return png.readUInt32BE(20) > png.readUInt32BE(16);
}
/** Light text on Kinora's dark page. */
const textShare = (file) => share(file, (...p) => Math.min(...p) > 150);

// --- The debugger of the app's page.
let ws;
let next = 0;
const waiting = new Map();
async function connect() {
  ws?.close();
  const page = await until("the page answers", 90, async () => {
    const pid = appPid();
    if (!pid) throw new Error("the app is not running");
    adb("forward", `tcp:${PORT}`, `localabstract:webview_devtools_remote_${pid}`);
    const targets = await (await fetch(`http://127.0.0.1:${PORT}/json`)).json();
    return targets.find((t) => t.type === "page");
  });
  ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((ok, no) => {
    ws.onopen = ok;
    ws.onerror = ws.onclose = () => no(new Error("no debugger"));
  });
  ws.onmessage = ({ data }) => {
    const m = JSON.parse(data);
    waiting.get(m.id)?.(m);
    waiting.delete(m.id);
  };
}
const send = (method, params = {}) =>
  new Promise((ok, no) => {
    if (ws.readyState !== WebSocket.OPEN) throw new Error("the page is gone");
    const id = ++next;
    const timer = setTimeout(() => {
      waiting.delete(id);
      no(new Error(`${method} got no answer`));
    }, 40_000);
    waiting.set(id, (m) => {
      clearTimeout(timer);
      if (m.error) no(new Error(`${method}: ${m.error.message}`));
      else ok(m.result);
    });
    ws.send(JSON.stringify({ id, method, params }));
  });
const evaluate = async (expression) => {
  const r = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
  return r.result.value;
};
const invoke = async (command, args = {}) => {
  const r = await evaluate(
    `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)}, ${JSON.stringify(args)})
      .then((ok) => ({ ok }), (error) => ({ error }))`,
  );
  if (r.error) throw new Error(`${command}: ${JSON.stringify(r.error)}`);
  return r.ok;
};
const state = () => invoke("player_state");
const go = (path) => evaluate(`void (location.hash = ${JSON.stringify(`#${path}`)})`);
const text = () => evaluate("document.body.innerText");
/** Touch the middle of the first element that fits, as a finger does. */
async function tap(what, find) {
  const at = await until(`there is ${what} to touch`, 20, () =>
    evaluate(`(() => {
      // What a dialog covers cannot be touched.
      const top = [...document.querySelectorAll("dialog[open], [role=dialog]")].at(-1) ?? document;
      const e = [...top.querySelectorAll("button, a")].find((e) => e.offsetParent !== null && (${find})(e.getAttribute("aria-label") ?? e.innerText.trim(), e));
      if (!e) return null;
      e.scrollIntoView({ block: "nearest" });
      const r = e.getBoundingClientRect();
      return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
    })()`),
  );
  const point = { x: at.x, y: at.y, id: 0 };
  await send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [point] });
  await send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
}
const named = (name) => `(n) => n === ${JSON.stringify(name)}`;

const failures = [];
async function part(name, fn) {
  console.log(`\n${name}`);
  const start = Date.now();
  try {
    await fn();
    console.log(`  (${((Date.now() - start) / 1000).toFixed(1)} s)`);
  } catch (e) {
    failures.push(`${name}: ${e.message}`);
    console.log(`  FAILED: ${e.message}`);
    try {
      screen(`failed-${failures.length}`);
      processes(`failed-${failures.length}`);
      stacks(`failed-${failures.length}`);
      if (/got no answer/.test(e.message)) {
        console.log("\nThe app hangs, so the other parts are left out.");
        writeFileSync(join(shots, "logcat.txt"), adb("logcat", "-d"));
        writeFileSync(join(shots, "kinora.log"), ownLog());
        process.exit(1);
      }
      // The next part has its access again (which ends the app if it had
      // none) and starts without what is open.
      shell(`appops set --uid ${APP} MANAGE_EXTERNAL_STORAGE allow`);
      await sleep(1000);
      launch();
      await connect();
      await evaluate("location.reload()");
      await sleep(2000);
      await connect();
    } catch {}
  }
}
/** Touch something of Android's own, by a part of its description in the screen's XML. */
async function tapAndroid(what, pattern) {
  const [x1, y1, x2, y2] = await until(`there is ${what} to touch`, 30, () => {
    shell("uiautomator dump /sdcard/screen.xml");
    const node = shell("cat /sdcard/screen.xml").match(/<node [^>]*>/g)?.find((n) => pattern.test(n) && /enabled="true"/.test(n));
    return node?.match(/bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"/)?.slice(1).map(Number);
  });
  shell(`input tap ${(x1 + x2) >> 1} ${(y1 + y2) >> 1}`);
}
/** Kinora's own log. A television's emulator has no `su`, but the copy tried there may be debugged. */
const ownLog = () => quiet(`su 0 sh -c 'cat /data/data/${APP}/files/kinora/logs/*'`) || quiet(`run-as ${APP} sh -c 'cat files/kinora/logs/*'`);
/** The app's process. A program it starts has its name too for a moment, so the one whose parent is not the app. */
function appPid() {
  const all = quiet("ps -A -o PID,PPID,NAME").split("\n").map((l) => l.trim().split(/\s+/)).filter((l) => l[2] === APP);
  return all.find(([, parent]) => !all.some(([pid]) => pid === parent))?.[0] ?? "";
}
const launch = () => shell(`am start -W -n ${APP}/.MainActivity`);
const mediaState = () => {
  const dump = shell("dumpsys media_session");
  const own = dump.slice(dump.indexOf(`package=${APP}`));
  return dump.includes(`package=${APP}`) ? own.match(/state=PlaybackState \{state=(?:\w+\()?(\d+)/)?.[1] : null;
};
const PLAYING = "3";
const PAUSED = "2";

// Called by test-screen-transfer.py on a disposable phone emulator.
if (process.env.KINORA_PHONE) {
  check(shell("getprop ro.kernel.qemu") === "1" || shell("getprop ro.boot.qemu") === "1", "test emulator");
  shell(`am force-stop ${APP}`);
  launch();
  await until("phone opens", 60, async () => {
    if (ws?.readyState !== WebSocket.OPEN) await connect();
    return evaluate('document.querySelector("h1")?.textContent');
  });
  const { KINORA_PHONE: username, KINORA_PASSWORD: password, KINORA_ADDRESS: address } = process.env;
  const item = Number(process.env.KINORA_ITEM);
  let server = (await invoke("remote_servers")).find(s => s.url === address);
  if (server && server.username !== username) {
    await invoke("remove_remote_server", { id: server.id });
    server = null;
  }
  server ??= await invoke("add_remote_server", { name: "Transfer", address, username, password });
  const { id, url, createdAt } = server;
  await invoke("set_remote_stream_quality", { id, maxHeight: null });
  await invoke("play_remote", { id, items: [item] });
  const location = `${url}/api/items/${item}/stream`;
  const snapshot = await until("new remote episode plays", 40, async () => {
    const s = await state();
    return s.location === location && !s.idle && s.hasVideo && s.tracks.some(t => t.kind === "subtitle") && s;
  });
  const command = (type, options = {}) => invoke("player_command", { command: { type, ...options } });
  await command("pause");
  const audio = snapshot.tracks.find(t => t.kind === "audio" && /^(en|eng)$/.test(t.language));
  const subtitle = snapshot.tracks.find(t => t.kind === "subtitle" && /^(sv|swe)$/.test(t.language));
  await command("set_audio_track", { id: audio.id });
  await command("set_subtitle_track", { id: subtitle.id });
  await command("seek_to", { seconds: 720 });
  await until("12:00 with English audio and Swedish subtitles", 25, async () => {
    const s = await state();
    return s.paused && Math.abs(s.position - 720) < 1 && s.audioTrack === audio.id && s.subtitleTrack === subtitle.id;
  });
  await invoke("save_profile_values", { values: [
    { kind: "languages", audio: [audio.language], subtitles: [subtitle.language], autoSelect: true },
  ] });
  await invoke("device_action", { id, action: "profile" });
  await invoke("cast_start", {
    address: process.env.KINORA_RECEIVER, name: "Test Cast", location, autoplay: true,
    streamServer: { id, url, username, createdAt, kind: "library" },
  });
  ws.close();
  shell(`am force-stop ${APP}`);
  await until("no app process remains during server playback", 10, () => !appPid());
  process.exit(0);
}

// --- Films and a song.
const media = mkdtempSync(join(tmpdir(), "kinora-"));
for (const d of ["Movies/Mina filmer åäö", "Music/Kinora"]) mkdirSync(join(media, d), { recursive: true });
const films = join(media, "Movies/Mina filmer åäö");
const ffmpeg = (...args) => execFileSync("ffmpeg", ["-v", "error", "-y", ...args]);
for (const [name, seconds] of [["Dune Part Two (2024)", 120], ["Gräns (2018)", 60]]) {
  ffmpeg("-f", "lavfi", "-i", `testsrc2=size=640x360:rate=25:duration=${seconds}`, "-f", "lavfi", "-i", `sine=frequency=440:duration=${seconds}`,
    "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-c:a", "aac", join(films, `${name}.mkv`));
}
writeFileSync(join(films, "Dune Part Two (2024).sv.srt"), "1\n00:00:00,000 --> 00:01:59,000\nHej från Kinora\n");
ffmpeg("-f", "lavfi", "-i", "color=orange:size=300x300", "-frames:v", "1", join(media, "cover.png"));
ffmpeg("-i", join(media, "cover.png"), join(media, "Music/Kinora/cover.jpg"));
for (const n of [1, 2]) {
  ffmpeg("-f", "lavfi", "-i", `sine=frequency=${220 * n}:duration=120`, "-i", join(media, "cover.png"), "-map", "0", "-map", "1", "-c:a", "libmp3lame", "-c:v", "copy",
    "-disposition:v", "attached_pic", "-metadata", `title=Song ${n}`, "-metadata", "artist=Test Artist", "-metadata", "album=Test Album", "-metadata", `track=${n}`, join(media, `Music/Kinora/${n}.mp3`));
}

console.log(`Android ${shell("getprop ro.build.version.release")} (API ${shell("getprop ro.build.version.sdk")}), ${shell("getprop ro.product.cpu.abilist")}`);
quiet(`pm uninstall ${APP}`);
adb("logcat", "-c");
// Android explains full screen once, in a window over the film.
shell("settings put secure immersive_mode_confirmations confirmed");
if (process.env.PREVIOUS_APK) {
  const { upgradeStep } = await import("./upgrade-test.mjs");
  const file = SD + "/Movies/upgrade.mkv";
  adb("push", join(films, "Dune Part Two (2024).mkv"), file);
  for (const mode of ["seed", "upgrade", "restored"]) {
    if (mode === "seed") adb("install", "-g", process.env.PREVIOUS_APK);
    if (mode === "upgrade") adb("install", "-r", "-g", apk);
    for (let attempt = 0; ; attempt++) {
      shell(`appops set --uid ${APP} MANAGE_EXTERNAL_STORAGE allow`);
      launch();
      await until("upgrade webview", 60, async () => {
        if (ws?.readyState !== WebSocket.OPEN) await connect();
        return evaluate('document.querySelector("h1")?.textContent');
      });
      try {
        await upgradeStep(mode, invoke, until, file);
        break;
      } catch (error) {
        // A cold emulator sometimes loses the old WebView mid-invoke.
        // Restart only this disposable fixture, never a migration or an
        // assertion. Don't replay a write into a partially seeded library.
        if (mode !== "seed" || attempt || error.message !== "Runtime.evaluate got no answer") throw error;
        console.warn("The baseline WebView stopped responding. Seeding it again from scratch.");
        ws.close();
        shell(`pm clear ${APP}`);
      }
    }
    ws.close();
    shell(`am force-stop ${APP}`);
  }
  shell(`rm ${file}`);
  shell(`pm uninstall ${APP}`);
}
adb("install", "-g", apk);
try {
  checkCastEncoder(apk, adb, shell, check);
} catch (error) {
  console.error(error);
  failures.push("Android Cast conversion: " + error.message);
}
adb("push", films, `${SD}/Movies/`);
adb("push", join(media, "Music/Kinora"), `${SD}/Music/`);
const [wide, high] = shell("wm size").match(/(\d+)x(\d+)/).slice(1).map(Number);
const TABLET = (Math.min(wide, high) * 160) / Number(shell("wm density").match(/(\d+)\s*$/)[1]) >= 600;
const TV = shell("pm list features").includes("android.software.leanback");
const FILMS = `${SD}/Movies/Mina filmer åäö`;
const DUNE = `${FILMS}/Dune Part Two (2024).mkv`;

/** Where every thread of the app is, when it does not answer. */
function stacks(name) {
  const pid = appPid();
  if (pid) writeFileSync(join(shots, `${name}-stacks.txt`), quiet(`su 0 debuggerd -b ${pid}`));
}
/** The app and the programs it has started (ffprobe, ffmpeg), and what they wait for. */
function processes(name) {
  const all = (quiet("su 0 ps -A -o PID,PPID,STAT,ETIME,WCHAN:24,ARGS") || quiet("ps -A -o PID,PPID,STAT,ETIME,WCHAN:24,ARGS")).split("\n");
  const app = appPid();
  const own = all.filter((l, i) => i === 0 || l.includes(APP) || /libff(probe|mpeg)/.test(l) || (app && l.trim().split(/\s+/)[1] === app));
  const threads = own
    .slice(1)
    .map((l) => l.trim().split(/\s+/)[0])
    .filter((pid) => pid !== app)
    .map((pid) => `\n== ${pid}\n${quiet(`su 0 sh -c 'cat /proc/${pid}/status /proc/${pid}/wchan; cat /proc/${pid}/stack; ls -l /proc/${pid}/fd'`)}`);
  writeFileSync(join(shots, `${name}-processes.txt`), own.join("\n") + threads.join("\n"));
}

/** Files, ffprobe, ffmpeg and mpv, asked directly. */
async function engine() {
  shell(`appops set --uid ${APP} MANAGE_EXTERNAL_STORAGE allow`);
  await sleep(1500);
  launch();
  await until("the app answers", 60, async () => {
    if (ws?.readyState !== WebSocket.OPEN) await connect();
    return (await invoke("app_info")).os === "android";
  });
  const abi = quiet(`dumpsys package ${APP}`).match(/primaryCpuAbi=(\S+)/)?.[1];
  console.log(`      runs as ${abi}`);
  const movies = await invoke("create_library", { name: "Filmer", kind: "movies" });
  await invoke("add_library_folder", { libraryId: movies.id, path: FILMS });
  await until("both films have a length and a picture", 180, async () => {
    const list = await invoke("list_items", { query: { libraryId: movies.id } });
    return list.length === 2 && list.every((i) => i.runtimeMs > 0 && i.poster);
  });
  await invoke("player_open", { location: DUNE });
  await until("the film plays", 60, async () => {
    const s = await state();
    return s?.location === DUNE && s.position > 2 && !s.paused;
  });
  await invoke("player_command", { command: { type: "seek_to", seconds: 60 } });
  await until("it seeks", 30, async () => (await state()).position > 61);
  await invoke("player_command", { command: { type: "stop" } });
}

await part("It starts", async () => {
  if (TV) {
    const entry = shell(`cmd package resolve-activity --brief -a android.intent.action.MAIN -c android.intent.category.LEANBACK_LAUNCHER ${APP}`);
    check(entry.includes(`${APP}/.MainActivity`), "it is on the television's home screen", entry);
    // The parts below need the films; "A television's files" gives the access with the remote control.
    shell(`appops set --uid ${APP} MANAGE_EXTERNAL_STORAGE allow`);
  }
  console.log(launch().replace(/^/gm, "    "));
  // Before Kinora's page there is an empty one that goes away.
  await until("Kinora's page is loaded", 90, async () => {
    if (ws?.readyState !== WebSocket.OPEN) await connect();
    return evaluate(`document.readyState === "complete" && !!document.getElementById("root")`);
  });
  const old = await evaluate("Number(/Chrome\\/(\\d+)/.exec(navigator.userAgent)[1])");
  if (old < 111) {
    await until("the page says that the WebView is too old", 30, () => evaluate(`document.getElementById("old-webview")?.innerText.includes(${JSON.stringify(String(old))})`));
    await until("and it can be read on the screen", 30, () => textShare(screen("old-webview")) > 0.005);
    console.log(`\nWebView ${old} is too old for Kinora's pages, and Kinora says so. What is under them is tried without them.`);
    await engine();
    process.exit(failures.length ? 1 : 0);
  }
  await until("the interface is drawn", 60, () => evaluate(`document.querySelector("h1")?.textContent`));
  const info = await invoke("app_info");
  check(info.os === "android", "the app says it runs on Android", info);
  const nav = await evaluate(`[...document.querySelectorAll("nav a")].map((a) => a.innerText.trim())`);
  check(TABLET || TV ? nav.length >= 10 : nav.length === 5, "every place is in the menu", nav);
  if (TV) await until("the first press of the remote control counts", 10, () => evaluate("document.hasFocus()"));
  screen("home");
});
if (failures.length) {
  writeFileSync(join(shots, "logcat.txt"), adb("logcat", "-d"));
  console.log("\nIt does not start, so there is nothing more to try.");
  process.exit(1);
}

if (!TV) await part("Files on the phone", async () => {
  await go("/");
  await tap("Open file", named("Open file"));
  await tap("the way to give access", named("Allow access"));
  await until("Android asks for access to the files", 20, () => /Settings|permission/i.test(quiet("dumpsys window | grep mCurrentFocus")));
  await tapAndroid("the switch", /checkable="true"/);
  await until("the access is given", 10, () => /allow/.test(shell(`appops get ${APP} MANAGE_EXTERNAL_STORAGE`)));
  screen("access");
  shell("input keyevent KEYCODE_BACK");
  await tap("the folder of films", named("Movies"));
  await tap("the folder in it", named("Mina filmer åäö"));
  await until("the film is in the list", 10, async () => (await text()).includes("Dune Part Two (2024).mkv"));
  await sleep(500);
  screen("picker");
  check(!(await text()).includes(".srt"), "files that are no films are left out");
  shell("input keyevent KEYCODE_BACK");
  await until("back goes up a folder", 10, async () => !(await text()).includes("Dune Part Two (2024).mkv"));
  shell("input keyevent KEYCODE_BACK");
  await sleep(500);
  shell("input keyevent KEYCODE_BACK");
  await until("and closes the list at the top", 10, () => evaluate(`!document.querySelector("dialog[open]")`));
});

let dune;
await part("Libraries", async () => {
  const movies = await invoke("create_library", { name: "Filmer", kind: "movies" });
  await invoke("add_library_folder", { libraryId: movies.id, path: FILMS });
  // ffprobe reads the films and ffmpeg makes the pictures.
  const items = await until("both films have a length and a picture", 120, async () => {
    const list = await invoke("list_items", { query: { libraryId: movies.id } });
    return list.length === 2 && list.every((i) => i.runtimeMs > 0 && i.poster) && list;
  });
  dune = items.find((i) => i.title === "Dune Part Two");
  check(dune?.year === 2024 && Math.abs(dune.runtimeMs - 120_000) < 500, "the name and length are right", items);
  const music = await invoke("create_library", { name: "Musik", kind: "music" });
  await invoke("add_library_folder", { libraryId: music.id, path: `${SD}/Music` });
  await until("the album is there with its cover", 60, async () => (await invoke("list_items", { query: { kinds: ["album"] } })).some((a) => a.title === "Test Album" && a.poster));
  await go("/movies");
  await until("the page shows both films with their pictures", 30, () =>
    evaluate(`document.body.innerText.includes("Gräns") && [...document.querySelectorAll("main img")].filter((i) => i.complete && i.naturalWidth > 0).length >= 2`),
  );
  await sleep(500);
  screen("movies");
  shell(`cp "${FILMS}/Gräns (2018).mkv" "${FILMS}/Sent (2020).mkv"`);
  await until("a film added later appears by itself", 60, async () => (await invoke("list_items", { query: { libraryId: movies.id } })).length === 3);
});

// --- A television: from here on only what a remote control has.
const press = async (key, times = 1) => {
  for (let i = 0; i < times; i++) {
    shell(`input keyevent KEYCODE_${key}`);
    await sleep(250);
  }
};
const focused = () =>
  evaluate(`(() => { const e = document.activeElement; return e && e !== document.body ? (e.getAttribute("aria-label") ?? e.innerText ?? "").trim().split("\\n")[0] || e.tagName : null; })()`);
/** Go to something with the arrows, as someone on a sofa does. */
async function walkTo(what, find) {
  const seen = [];
  for (let i = 0; i < 40; i++) {
    const at = await evaluate(`(() => {
      const top = [...document.querySelectorAll("dialog[open], [role=dialog]")].at(-1) ?? document;
      const name = (e) => (e.getAttribute("aria-label") ?? e.innerText ?? "").trim();
      const to = [...top.querySelectorAll("a, button, input, select")].find((e) => e.getClientRects().length && (${find})(name(e), e));
      if (!to) return "missing";
      const from = document.activeElement;
      if (from === to) return "there";
      const a = from === document.body ? { x: 0, y: 0, width: 0, height: 0 } : from.getBoundingClientRect(), b = to.getBoundingClientRect();
      return { dx: b.x + b.width / 2 - a.x - a.width / 2, dy: b.y + b.height / 2 - a.y - a.height / 2, nav: !!to.closest("nav") - !!from.closest("nav"), name: name(from) };
    })()`);
    if (at === "there") {
      console.log(`  ok: the arrows reach ${what} (${i} presses)`);
      return;
    }
    if (at === "missing") await sleep(300);
    else {
      const stuck = seen.filter((n) => n === at.name).length;
      seen.push(at.name);
      // The menu is beside the page; elsewhere the longer way first.
      const across = at.nav !== 0 || (Math.abs(at.dy) < 15) !== stuck % 2 > 0;
      if (across) await press((at.nav || at.dx) > 0 === (at.nav === 0) ? "DPAD_RIGHT" : "DPAD_LEFT");
      else await press(at.dy > 0 ? "DPAD_DOWN" : "DPAD_UP");
    }
  }
  throw new Error(`the arrows do not reach ${what}: ${seen.join(" > ")}`);
}

if (TV) {
  await part("A television's page", async () => {
    check((await evaluate("window.__KINORA_TV__")) === true, "the page knows that it is on a television");
    await go("/");
    await until("something has the focus at once", 15, focused);
    console.log(`      it is ${await focused()}`);
    await walkTo("Movies in the menu", `(n, e) => n === "Movies" && !!e.closest("nav")`);
    await press("DPAD_CENTER");
    await until("OK opens it", 10, async () => (await evaluate("location.hash")) === "#/movies");
    screen("tv-menu");
    await press("DPAD_RIGHT");
    await until("right goes into the page", 5, () => evaluate(`!!document.activeElement.closest("main")`));
    screen("tv-movies");
  });
  await part("A television's film", async () => {
    await go("/movies");
    await walkTo("the film", `(n) => n.includes("Dune Part Two")`);
    await press("DPAD_CENTER");
    await until("OK opens its page", 10, async () => (await evaluate("location.hash")).includes("/item/"));
    await sleep(1500);
    screen("tv-item");
    await walkTo("Play", `(n, e) => /^(Play|Resume)/.test(n) && !!e.closest("main")`);
    await press("DPAD_CENTER");
    const s = await until("it plays", 40, async () => {
      const s = await state();
      return s?.location === DUNE && s.position > 1 && !s.paused && s;
    });
    console.log(`      decoder: ${s.hwdec}, ${s.width}x${s.height}`);
    await filmShows("tv-film");
    await until("the controls go away by themselves", 15, () => evaluate(`!document.querySelector("[aria-label=Pause]")`));
    const before = (await state()).position;
    await press("DPAD_RIGHT", 2);
    await until("right skips", 10, async () => (await state()).position > before + 15);
    await press("DPAD_CENTER");
    await until("OK pauses", 10, async () => (await state()).paused);
    check((await focused()) === "Play", "and Play has the focus", await focused());
    screen("tv-controls");
    await press("DPAD_CENTER");
    await until("OK again plays on", 10, async () => !(await state()).paused);
    await press("MEDIA_PLAY_PAUSE");
    await until("the remote's pause button pauses", 10, async () => (await state()).paused);
    const paused = (await state()).position;
    await press("MEDIA_REWIND");
    await until("its rewind button goes back", 10, async () => (await state()).position < paused - 5);
    await press("MEDIA_FAST_FORWARD");
    await until("and the one for forward goes on", 10, async () => (await state()).position > paused - 5);
    await walkTo("the subtitles", `(n) => n.startsWith("Subtitles")`);
    await press("DPAD_CENTER");
    await until("the menu opens with a choice in focus", 5, () => evaluate(`!!document.activeElement.closest("[role=dialog]")`));
    screen("tv-subtitles");
    await press("BACK");
    await until("back closes the menu", 5, () => evaluate(`!document.querySelector("[role=dialog]")`));
    check((await focused())?.startsWith("Subtitles"), "and its button has the focus again", await focused());
    await press("BACK");
    await until("back leaves the film", 10, async () => (await evaluate("location.hash")).includes("/item/"));
    await until("the film no longer covers the page", 15, () => {
      // Check both edges. The collapsed TV rail now leaves room for
      // the poster (a frame from the test film) in the left fifth.
      const shot = screen("tv-back");
      return filmShare(shot, "iw/16:ih/2:0:ih/4") < 0.1 &&
        filmShare(shot, "iw/5:ih/2:iw*4/5:ih/4") < 0.1;
    });
    await invoke("player_command", { command: { type: "stop" } });
    await press("BACK");
    await until("back goes to the list, on the film", 10, async () => (await focused())?.includes("Dune Part Two"));
  });
  await part("A television's search", async () => {
    await go("/");
    await walkTo("the search box", `(n, e) => e.id === "search-all-libraries"`);
    screen("tv-search-focus");
    // Which of them says it differs between versions of Android.
    const keyboard = () => /mInputShown=true|mIsInputViewShown=true/.test(shell("dumpsys input_method"));
    check(!keyboard(), "arrows leave the keyboard closed");
    await press("DPAD_CENTER");
    await until("OK opens Android's keyboard", 10, keyboard);
    screen("tv-keyboard");
    shell("input text dune");
    await until("the film is found", 15, async () => /Dune Part Two/.test(await text()));
    if (keyboard()) await press("BACK");
    await walkTo("what was found", `(n, e) => n.includes("Dune Part Two") && !!e.closest("main")`);
    screen("tv-search");
  });
  await part("A television's music", async () => {
    await go("/music");
    await walkTo("the album", `(n) => n.includes("Test Album")`);
    await press("DPAD_CENTER");
    await sleep(1500);
    await walkTo("Play Song 1", `(n, e) => n === "Play Song 1" && !!e.closest("main tr")`);
    await press("DPAD_CENTER");
    await until("it plays", 30, async () => {
      const s = await state();
      return s?.location?.endsWith("/1.mp3") && s.position > 1;
    });
    screen("tv-music");
    await press("MEDIA_NEXT");
    await until("the next button takes the next song", 15, async () => (await state()).location?.endsWith("/2.mp3"));
    await press("MEDIA_STOP");
    await until("and stop stops", 10, async () => !(await state())?.location);
  });
  await part("A television's files", async () => {
    // As in a new installation. Denied for the user id instead, it would stay
    // so on Android 14, whose switch is only for the package.
    shell(`appops set --uid ${APP} MANAGE_EXTERNAL_STORAGE default`);
    shell(`appops set ${APP} MANAGE_EXTERNAL_STORAGE default`);
    await sleep(1500);
    launch();
    await connect();
    await until("the interface is drawn", 60, () => evaluate(`document.querySelector("h1")?.textContent`));
    await until("the page has the focus", 10, () => evaluate("document.hasFocus()"));
    await go("/");
    await walkTo("Open file", `(n) => n === "Open file"`);
    await press("DPAD_CENTER");
    check((await invoke("storage_access")) === false, "Kinora has no access to the files yet");
    await walkTo("Allow access", `(n) => n === "Allow access"`);
    await press("DPAD_CENTER");
    await until("Android's settings open", 20, () => /settings/i.test(quiet("dumpsys window | grep mCurrentFocus")));
    await sleep(2500);
    screen("tv-access");
    console.log(`      ${quiet("dumpsys window | grep mCurrentFocus").trim()}`);
    // Every app has a switch on a television: down to Kinora's, and no other is touched.
    const onKinora = () => {
      shell("uiautomator dump /sdcard/screen.xml");
      const xml = shell("cat /sdcard/screen.xml");
      const row = xml.slice(xml.search(/<node [^>]*focused="true"/));
      return /^<node [^>]*focused="true"/.test(row) && /text="([^"]+)"/.exec(row)?.[1] === "Kinora";
    };
    for (let i = 0; i < 12 && !onKinora(); i++) await press("DPAD_DOWN");
    check(onKinora(), "down leads to Kinora's switch");
    await press("DPAD_CENTER");
    await until("OK turns it on", 10, () => /allow/.test(shell(`appops get ${APP} MANAGE_EXTERNAL_STORAGE`)));
    screen("tv-access-given");
    const list = () => evaluate(`document.querySelector("dialog[open]")?.innerText ?? ""`);
    await press("BACK");
    await until("back leads to the files in Kinora", 20, async () => (await list()).includes("Movies"));
    await walkTo("the folder of films", `(n) => n.startsWith("Movies")`);
    await press("DPAD_CENTER");
    await walkTo("the folder in it", `(n) => n.startsWith("Mina filmer")`);
    await press("DPAD_CENTER");
    await walkTo("the film", `(n) => n.startsWith("Dune Part Two (2024).mkv")`);
    screen("tv-files");
    for (let i = 0; i < 5 && (await list()); i++) {
      await press("BACK");
      await sleep(500);
    }
    check(!(await list()), "back closes the files");
  });
  await part("Every page on a television", async () => {
    launch();
    await connect();
    await until("the interface is drawn", 60, () => evaluate(`document.querySelector("h1")?.textContent`));
    for (const path of ["/tv", "/collections", "/playlists", "/streams", "/network", "/downloads", "/plugins", "/settings", "/settings/playback", "/settings/streams", "/settings/about"]) {
      await go(path);
      await sleep(1500);
      const at = await until(`${path} has something in focus`, 8, async () => (await evaluate(`!document.querySelector("dialog[open]") && !!document.activeElement.closest("main")`)) && focused());
      check(!!at, `it is ${at}`);
      screen(`tv${path.replaceAll("/", "-")}`);
      if (path === "/settings/streams") {
        for (const service of ["Real-Debrid", "Stremio add-ons"]) {
          await walkTo(service, named(service));
          await press("DPAD_CENTER");
          await until(`${service} opens`, 10, () =>
            evaluate(`document.querySelector("dialog[open]")?.getAttribute("aria-label") === ${JSON.stringify(service)}`));
          await press("BACK");
          await until(`Back returns to ${service}`, 10, async () => (await focused()) === service);
        }
      }
    }
  });
  await part("It ran without crashing", async () => {
    const log = adb("logcat", "-d");
    writeFileSync(join(shots, "logcat.txt"), log);
    writeFileSync(join(shots, "kinora.log"), ownLog());
    check(!new RegExp(`(FATAL EXCEPTION|Fatal signal)[^]{0,400}${APP.replace(".", "\\.")}`).test(log), "no crash in Android's log");
  });
  console.log(failures.length ? `\n${failures.length} failed:\n${failures.join("\n")}` : "\nEverything works.");
  process.exit(failures.length ? 1 : 0);
}

/** The film is on the screen, and not only in mpv. */
async function filmShows(name) {
  try {
    await until("the film is on the screen", 20, async () => {
      const share = filmShare(screen(name));
      if (share < 0.5) throw new Error(`the film's colours have ${Math.round(share * 100)} % of the middle`);
      return true;
    });
  } catch (e) {
    // What covers it?
    writeFileSync(join(shots, `${name}-layers.txt`), quiet("dumpsys SurfaceFlinger"));
    const page = await evaluate(`JSON.stringify([...document.querySelectorAll("html, body, body *")].slice(0, 40)
      .map((e) => [e.tagName, e.className?.toString().slice(0, 60), getComputedStyle(e).backgroundColor, getComputedStyle(e).colorScheme])
      .filter((x) => !x[2].endsWith(", 0)") || x[0] === "HTML"))`);
    console.log(`     opaque on the page: ${page}`);
    for (const [what, css] of [["light", "html{color-scheme:light!important}"], ["empty", "body{display:none!important}"], ["both", "html{color-scheme:light!important}body{display:none!important}"]]) {
      await evaluate(`(() => { const s = document.createElement("style"); s.id = "probe"; s.textContent = ${JSON.stringify(css)}; document.head.append(s); })()`);
      await sleep(1200);
      console.log(`     with ${what}: ${Math.round(filmShare(screen(`${name}-${what}`)) * 100)} %`);
      await evaluate(`document.getElementById("probe").remove()`);
    }
    throw e;
  }
}

await part("A film", async () => {
  await go("/movies");
  await tap("the film", `(n, e) => e.tagName === "A" && e.innerText.includes("Dune Part Two")`);
  await until("its page opens", 15, async () => (await text()).includes("Mark watched"));
  await sleep(700);
  screen("item");
  await tap("Play", named("Play"));
  const s = await until("it plays", 60, async () => {
    const s = await state();
    return s?.position > 2 && s.hasVideo && s;
  });
  console.log(`     decoder: ${s.hwdec ?? "software"}, ${s.width}x${s.height}`);
  check(s.location === DUNE, "it is the file itself", s.location);
  check(s.tracks.some((t) => t.kind === "subtitle"), "with the subtitle file beside it", s.tracks);
  check((await evaluate("location.hash")) === "#/player", "the film has the whole screen");
  await filmShows("film");
  // Android 16 leaves that to the user on a large screen.
  if (!TABLET) await until("the phone turns to the side", 10, () => !isUpright(screen("film")));
  const before = (await state()).position;
  await sleep(3000);
  const after = (await state()).position;
  check(after - before > 2 && after - before < 4.5, "it keeps time", after - before);
  await until("the controls go away by themselves", 15, () => evaluate(`!document.querySelector('[aria-label="Pause"]')`));
  screen("film-only");
  shell(`input tap ${Math.max(wide, high) / 2} ${Math.min(wide, high) / 4}`);
  await until("a touch brings them back", 10, () => evaluate(`!!document.querySelector('[aria-label="Pause"]')`));
  await tap("Pause", named("Pause"));
  await until("the film pauses", 10, async () => (await state()).paused);
  // Only now: a picture takes seconds on a large screen, and the controls of a
  // film that plays are gone by then.
  screen("film-controls");
  await tap("the subtitles", named("Subtitles"));
  await until("the subtitles can be chosen", 10, async () => (await text()).includes("Find subtitles"));
  await sleep(500);
  screen("film-subtitles");
  shell("input keyevent KEYCODE_BACK");
  await until("back closes the menu, not the film", 10, async () => !(await text()).includes("Find subtitles"));
  check((await evaluate("location.hash")) === "#/player", "the film is still there");
  await invoke("player_command", { command: { type: "seek_to", seconds: 60 } });
  await until("seeking works", 15, async () => Math.abs((await state()).position - 60) < 2);
  await invoke("player_command", { command: { type: "play" } });
});

await part("A screenshot", async () => {
  const saved = await invoke("player_screenshot", { withSubtitles: true });
  check(saved.startsWith("Pictures/Kinora/"), "it goes to the phone's pictures", saved);
  adb("pull", `${SD}/${saved}`, join(shots, "from-kinora.png"));
  check(filmShare(join(shots, "from-kinora.png")) > 0.5, "it shows the film");
});

await part("Buttons outside the app", async () => {
  await until("Android knows what plays", 15, () => mediaState() === PLAYING);
  check(shell("dumpsys media_session").includes("Dune Part Two"), "with its title");
  shell("input keyevent KEYCODE_MEDIA_PAUSE");
  await until("the pause button of a headset pauses", 10, async () => (await state()).paused && mediaState() === PAUSED);
  shell("input keyevent KEYCODE_MEDIA_PLAY");
  await until("the play button plays", 10, async () => !(await state()).paused);
  shell("cmd statusbar expand-notifications");
  await sleep(2500);
  screen("notification");
  shell("cmd statusbar collapse");
  await sleep(1000);
});

await part("Away from a film and back", async () => {
  const pip = shell("pm list features").includes("android.software.picture_in_picture");
  const pinned = () => /(?:mode|windowingMode)=pinned\b/i.test(shell("dumpsys activity activities"));
  if (pip) {
    const before = (await state()).position;
    shell("input keyevent KEYCODE_HOME");
    await until("Home opens picture-in-picture", 15, pinned);
    await until("the film continues in picture-in-picture", 12, async () =>
      mediaState() === PLAYING && (await state()).position > before + 2,
    );
    screen("picture-in-picture");
    launch();
    await until("reopening restores the player", 15, () => !pinned());
    await filmShows("film-after-pip");
  }

  // With PiP unavailable, a film that nobody can see must still pause.
  if (pip) shell(`appops set ${APP} PICTURE_IN_PICTURE ignore`);
  try {
    await invoke("player_command", { command: { type: "play" } });
    shell("input keyevent KEYCODE_HOME");
    await until("the film pauses without PiP", 15, () => mediaState() === PAUSED);
    await sleep(1000);
    launch();
    await until("it is there again, paused", 15, async () => (await state()).paused);
  } finally {
    if (pip) shell(`appops set ${APP} PICTURE_IN_PICTURE default`);
  }
  await invoke("player_command", { command: { type: "play" } });
  await filmShows("film-again");
  shell("input keyevent KEYCODE_BACK");
  await until("back leaves the film", 15, async () => (await evaluate("location.hash")) !== "#/player");
  await until("the bottom bar is back", 10, () => evaluate(`!!document.querySelector("nav a")`));
  if (!TABLET) await until("the phone is upright again", 15, () => isUpright(screen("mini-player")));
  await until("the video shows inside the mini player", 20, async () => {
    const crop = await evaluate(`(() => {
      const r = document.querySelector("[data-mini-player]")?.getBoundingClientRect();
      if (!r || r.bottom > document.querySelector("main").getBoundingClientRect().bottom) return null;
      // Use the inner portion, away from controls and the system bar insets.
      return [r.width * .6, r.height * .35, r.x + r.width * .2, r.y + r.height * .5]
        .map(n => Math.round(n * devicePixelRatio)).join(":");
    })()`);
    if (!crop) return false;
    const shot = screen("mini-player");
    return filmShare(shot, crop) > 0.5 && filmShare(shot, "iw/2:ih/6:iw/4:ih/8") < 0.4;
  });
  await tap("the mini player", named("Open full screen"));
  await until("it opens the same film", 15, async () => (await state()).location === DUNE && (await evaluate("location.hash")) === "#/player");
  await filmShows("film-restored");
  await invoke("player_command", { command: { type: "stop" } });
  await until("where it stopped is remembered", 15, async () => (await invoke("home_rows")).continueWatching.some((i) => i.id === dune.id && i.positionMs > 50_000));
});

await part("The window made anew", async () => {
  // Another wallpaper gives Android other colours.
  const theme = "settings put secure theme_customization_overlay_packages";
  const colour = (c) => shell(`${theme} '{"android.theme.customization.system_palette":"${c}","android.theme.customization.color_source":"preset"}'`);
  await go("/movies");
  await until("the films are there", 20, async () => /Dune/.test(await text()));
  await evaluate("void (window.__same = true)");
  colour("FF0000");
  await sleep(5000);
  colour("00FF00");
  await sleep(5000);
  check((await evaluate("window.__same")) === true, "other colours in Android leave the page alone");
  // Android ends an app nobody sees when it needs the memory. It comes back to its place.
  const before = appPid();
  shell("input keyevent KEYCODE_HOME");
  await sleep(3000);
  await until("Android ends the app", 30, () => {
    shell(`am kill ${APP}`);
    return appPid() !== before;
  });
  launch();
  await connect();
  await until("the app is back where it was", 60, async () => (await evaluate("location.hash")) === "#/movies" && /Dune/.test(await text()));
  await go("/");
});

await part("Music with the app away", async () => {
  const tracks = await invoke("list_items", { query: { kinds: ["track"], sort: "number" } });
  await invoke("play_items", { ids: tracks.map((t) => t.id), start: 0 });
  await until("the song plays", 30, async () => (await state()).position > 1);
  check(!(await state()).hasVideo, "its cover is not a film");
  await go("/player");
  await sleep(1200);
  screen("music");
  shell("input keyevent KEYCODE_HOME");
  await sleep(2000);
  const before = (await state()).position;
  await sleep(4000);
  const after = (await state()).position;
  check(after - before > 3, "it goes on with the app away", after - before);
  shell("input keyevent KEYCODE_MEDIA_NEXT");
  await until("the next button takes the next song", 15, () => /Song 2/.test(shell("dumpsys media_session")));
  shell("input keyevent KEYCODE_SLEEP");
  await sleep(4000);
  check((await state()).position > 1 && !(await state()).paused, "and with the screen off");
  shell("input keyevent KEYCODE_WAKEUP");
  shell("wm dismiss-keyguard");
  launch();
  await sleep(1000);
  await invoke("player_command", { command: { type: "stop" } });
  await until("the notification goes when it stops", 15, () => mediaState() !== PLAYING);
});

await part("Open with Kinora", async () => {
  shell(`content call --uri content://media --method scan_volume --arg external_primary`);
  const row = await until("Android has listed the film", 30, () =>
    shell(`content query --uri content://media/external/video/media --projection _id:_display_name`).split("\n").find((l) => l.includes("Gräns")),
  );
  const id = row.match(/_id=(\d+)/)[1];
  shell(`am start -a android.intent.action.VIEW -d content://media/external/video/media/${id} -t video/x-matroska --grant-read-uri-permission -n ${APP}/.MainActivity`);
  const s = await until("the film another app offers plays", 40, async () => {
    const s = await state();
    return s?.location?.includes("Gr") && s.position > 0.5 && s;
  });
  check(s.location === `${FILMS}/Gräns (2018).mkv`, "as the file in the library", s.location);
  await invoke("player_command", { command: { type: "stop" } });
  // Without access to all files only the document itself can be read.
  shell(`appops set --uid ${APP} MANAGE_EXTERNAL_STORAGE deny`);
  shell(`am start -a android.intent.action.VIEW -d content://media/external/video/media/${id} -t video/x-matroska --grant-read-uri-permission -n ${APP}/.MainActivity`);
  await connect();
  await until("and without access to the files", 40, async () => {
    const s = await state();
    if (s?.location?.startsWith("content://") && s.position > 0.5) return true;
    throw new Error(`${s?.location} at ${s?.position}`);
  });
  // The title lives in the controls, which can auto-hide while the
  // debugger reconnects. Reveal them just as a viewer would.
  await until("it is shown with its name", 15, async () => {
    if (await evaluate(`!!document.querySelector('[aria-label="Show the controls"]')`)) {
      await tap("the video", named("Show the controls"));
    }
    return evaluate(`location.hash === "#/player" && /Gr.ns \\(2018\\)/.test(document.querySelector("[data-watching] h1")?.textContent ?? "")`);
  });
  await invoke("player_command", { command: { type: "stop" } });
  shell(`appops set --uid ${APP} MANAGE_EXTERNAL_STORAGE allow`);
  await sleep(1000);
  launch();
  await connect();
  await go("/");
});

await part("A backup", async () => {
  const path = `${SD}/Download/kinora-test.db`;
  await invoke("backup_database", { destination: path });
  check(Number(shell(`stat -c %s ${path}`)) > 20_000, "it is in the folder chosen");
  await invoke("backup_database", { destination: path });
});

await part("The internet and the network", async () => {
  const found = await invoke("search_metadata", { itemId: dune.id, query: "Dune" }).catch((e) => String(e));
  console.log(`     film search without a key: ${JSON.stringify(found).slice(0, 200)}`);
  const show = await invoke("create_library", { name: "Serier", kind: "tv" });
  shell(`mkdir -p "${SD}/Movies/Serier/Severance" && cp "${FILMS}/Gräns (2018).mkv" "${SD}/Movies/Serier/Severance/Severance S01E01.mkv"`);
  await invoke("add_library_folder", { libraryId: show.id, path: `${SD}/Movies/Serier` });
  const item = await until("the series is there", 60, async () => (await invoke("list_items", { query: { kinds: ["show"] } }))[0]);
  const hits = await invoke("search_metadata", { itemId: item.id, query: "Severance" });
  check(hits.length > 0, "a series is found at TVmaze over HTTPS", hits);

  if (spawnSync("curl", ["-s", "http://127.0.0.1:8090/"]).status !== 0) return console.log("     (no WebDAV server to try)");
  // 10.0.2.2 is the emulator's name for the computer it runs on.
  const source = await invoke("add_network_source", { name: "NAS", uri: "http://10.0.2.2:8090/media", username: "kinora", password: "test-pass" });
  const listing = await invoke("browse_network", { id: source.id, path: "" });
  check(listing.entries.length > 0, "a folder on the network opens with its password", listing);
  shell(`am force-stop ${APP}`);
  launch();
  await connect();
  await until("the app is there again", 60, () => evaluate(`document.querySelector("h1")?.textContent`));
  check((await invoke("browse_network", { id: source.id, path: "" })).entries.length > 0, "the password is kept");
  check((await invoke("list_libraries")).length === 3, "and the libraries");
  const search = (word) => quiet(`su 0 grep -rl ${word} /data/data/${APP}`);
  check(search("10.0.2.2") !== "", "the address is found in the app's files");
  const secrets = search("test-pass");
  check(secrets === "", "the password is nowhere in clear text", secrets);
});

await part("Streaming services in Settings", async () => {
  await go("/settings/streams");
  for (const [service, field] of [["Real-Debrid", "token"], ["Stremio add-ons", "manifest"]]) {
    await tap(service, named(service));
    await until(`${service} opens with an empty private field`, 15, () =>
      evaluate(`document.querySelector('dialog[open] input[type=password][name=${field}]')?.value === ""`));
    await tap("Close", named("Close"));
    await until("the service closes", 10, () => evaluate(`!document.querySelector("dialog[open]")`));
  }
});

await part("Open Streams, inside the app", async () => {
  await go("/streams");
  await until("it is offered, and no terminal", 30, async () => {
    const page = await text();
    return page.includes("Install Open Streams") && !page.includes("npm start");
  });
  screen("streams-install");
  check(await evaluate(`!document.querySelector('main button[aria-label="Real-Debrid"], main button[aria-label="Stremio add-ons"]')`),
    "Streams has no account or add-on buttons");
  await tap("Install", named("Install"));
  await until("it runs in the app", 30, async () => (await text()).includes("Running inside Kinora"));
  check((await invoke("list_plugins")).some((p) => p.id === "org.kinora.open-streams" && p.status === "running" && p.granted.length === 1), "with what it asked for");
  // Its films come from the Internet Archive, which is down now and then.
  const archive = await fetch("https://archive.org/advancedsearch.php?q=mediatype:movies&rows=1&output=json", { signal: AbortSignal.timeout(20_000) }).then((r) => r.ok, () => false);
  const films = `document.querySelectorAll('ul[aria-label="Open films"] li').length`;
  if (archive) await until("it lists films", 60, () => evaluate(films));
  else console.log("     (the Internet Archive does not answer, so its films are not tried)");
  await sleep(1500);
  screen("streams-films");
  shell(`am force-stop ${APP}`);
  launch();
  await connect();
  await until("the app is there again", 60, () => evaluate(`document.querySelector("h1")?.textContent`));
  await go("/streams");
  await until("it is still installed", 30, async () => (await text()).includes("Running inside Kinora"));
});

await part("A film over BitTorrent", async () => {
  // Two films in one torrent, of which only the chosen one is downloaded.
  const both = join(mkdtempSync(join(tmpdir(), "kinora-films-")), "Two films");
  const [first, second] = ["Dune Part Two (2024).mkv", "Gräns (2018).mkv"];
  mkdirSync(both);
  for (const name of [first, second]) copyFileSync(join(films, name), join(both, name));
  const share = await shareTorrent(both, { host: "10.0.2.2" });
  const onDevice = (name) => {
    const du = (folder) => `du -k "${folder}/kinora/cache/torrents/Two films/${name}"`;
    const out = quiet(`su 0 ${du(`/data/data/${APP}/files`)}`) || quiet(`run-as ${APP} ${du("files")}`);
    check(/^\d+/.test(out), `${name} has a size on the device`, out);
    return parseInt(out, 10) * 1024;
  };
  try {
    const play = async (what, source, name) => {
      const { url, filename } = await invoke("stream_plugin_torrent", { request: { source, filename: name } });
      check(filename === name, `${what} has the film`, filename);
      await invoke("play_locations", { locations: [url], start: 0, titles: [name] });
      await until("it plays", 60, async () => {
        const s = await state();
        return s?.location === url && s.hasVideo && s.position > 2;
      });
      await invoke("player_command", { command: { type: "seek_to", seconds: 40 } });
      await until("it seeks", 30, async () => (await state()).position > 41);
      await invoke("player_command", { command: { type: "stop" } });
    };
    await play("a magnet link", share.magnet, second);
    // A piece can hold the end of one film and the start of the next.
    const other = onDevice(first);
    check(other <= 256 * 1024 && other < statSync(join(both, first)).size / 2, "the other film is not downloaded", other);
    await play("the same torrent", share.magnet, first);
    // The files of the last run are there: they are used, not in the way.
    shell(`am force-stop ${APP}`);
    launch();
    await connect();
    await until("the app is there again", 60, () => evaluate(`document.querySelector("h1")?.textContent`));
    await play("a .torrent file, after a restart,", share.torrent, second);
  } finally {
    share.stop();
  }
});

// Exercise offline playback through the installed app on the emulator only.
// Use the same episode key before and after the network transition.
if (shell("getprop ro.kernel.qemu") === "1" || shell("getprop ro.boot.qemu") === "1") {
  await part("offline episode and watch status after reconnect", async () => {
    const folder = mkdtempSync(join(tmpdir(), "kinora-offline-"));
    const filename = "Demo.S01E01.mkv";
    copyFileSync(join(films, "Gräns (2018).mkv"), join(folder, filename));
    const share = await shareTorrent(folder, { host: "10.0.2.2", port: 8092, peerPort: 6892 });
    const series = "kinora-stream://v1/demo/series/offline";
    const location = series + "/1/1";
    let id;
    try {
      const stream = { location, title: "Offline · S01E01", year: null, poster: null,
        filename, quality: "720p", kind: "torrent", source: share.magnet };
      ({ id } = await invoke("download_stream", { stream, url: share.magnet }));
      await until("the copy is complete", 90, async () =>
        (await invoke("downloads")).find(d => d.id === id)?.status === "done");
    } finally {
      share.stop();
    }
    const airplane = () => shell("settings get global airplane_mode_on");
    const wifi = shell("settings get global wifi_on") === "1";
    check(airplane() === "0", "emulator starts online");
    const watched = async () => (await invoke("stream_progress", { location: series }))
      .some(p => p.location === location && p.watched);
    try {
      shell("cmd connectivity airplane-mode enable");
      shell("svc wifi disable");
      await until("airplane mode with Wi-Fi off", 15, () =>
        airplane() === "1" && shell("settings get global wifi_on") === "0");
      await invoke("play_download", { id });
      await until("local video plays offline", 30, async () => {
        const s = await state();
        return s?.location === location && s.hasVideo && s.position > 2;
      });
      await invoke("player_command", { command: { type: "seek_to", seconds: 54 } });
      await until("episode completes offline", 30, watched);
    } finally {
      shell("cmd connectivity airplane-mode disable");
      shell("svc wifi " + (wifi ? "enable" : "disable"));
    }
    await until("emulator reconnects", 30, () => airplane() === "0" && evaluate("navigator.onLine"));
    await invoke("remove_download", { id });
    check(await watched(), "episode remains watched after reconnect and cleanup");
  });
}

await part("Swedish, and every page", async () => {
  const settings = await invoke("get_settings");
  settings.interface.language = "sv";
  await invoke("save_settings", { settings });
  await evaluate("location.reload()");
  await sleep(1500);
  await connect();
  await until("the interface is in Swedish", 30, async () => (await text()).includes("Hem"));
  for (const page of ["/", "/movies", "/music", "/more", "/streams", "/network", "/downloads", "/plugins", "/settings/libraries", "/settings/playback", "/settings/streams", "/settings/data", "/settings/about"]) {
    await go(page);
    await sleep(700);
    await until(`${page} is loaded`, 20, () => evaluate(`!document.querySelector("main .animate-pulse, main [aria-busy=true]")`));
    const wide = await evaluate(`(() => { const m = document.querySelector("main"); return m.scrollWidth - m.clientWidth; })()`);
    check(wide <= 0, `${page} fits`, wide);
    screen(`sv${page.replaceAll("/", "-")}`);
  }
});

await part("It ran without crashing", async () => {
  const log = adb("logcat", "-d");
  writeFileSync(join(shots, "logcat.txt"), log);
  // Where every thread was when the app hung, if it did.
  writeFileSync(join(shots, "anr.txt"), quiet("su 0 sh -c 'cat /data/anr/*'"));
  const bad = log.split("\n").filter((l) => /FATAL EXCEPTION|Fatal signal|ANR in app\.kinora|JNI DETECTED ERROR/.test(l));
  check(bad.length === 0, "no crash in Android's log", bad.slice(0, 5));
  const own = ownLog();
  writeFileSync(join(shots, "kinora.log"), own);
  check(own.includes("starting Kinora"), "Kinora keeps a log");
  const errors = own.split("\n").filter((l) => /\bERROR\b/.test(l));
  check(errors.length === 0, "no error in Kinora's", errors.slice(0, 5));
});

ws?.close();
console.log(failures.length ? `\n${failures.length} parts failed:\n${failures.join("\n")}` : "\nEverything works.");
process.exit(failures.length ? 1 : 0);
