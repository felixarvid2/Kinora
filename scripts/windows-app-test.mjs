// Drives the installed Windows app: makes a library of generated films, looks
// at it in the interface, plays a film with the libmpv, ffmpeg and ffprobe
// that were installed with it, and closes it again.
//
//   node scripts/windows-app-test.mjs <install folder> <folder for screenshots>
//
// The page is reached through WebView2's debugging port, which is open only
// because of the environment variable set here. Needs Node 22 (WebSocket).
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const [app, shots] = process.argv.slice(2).map((p) => resolve(p));
const PORT = 9333;
const root = process.env.KINORA_TEST_ROOT || mkdtempSync(join(tmpdir(), "kinora-"));
// Spaces and letters outside ASCII, as in many real folders.
const films = join(root, "Mina filmer åäö");
const data = join(root, "Data åäö");
mkdirSync(films, { recursive: true });
mkdirSync(shots, { recursive: true });

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
function check(ok, what, got) {
  if (!ok) throw new Error(`${what}${got === undefined ? "" : `: ${JSON.stringify(got)}`}`);
  console.log(`ok: ${what}`);
}
async function until(what, seconds, fn) {
  const end = Date.now() + seconds * 1000;
  let last;
  while (Date.now() < end) {
    try {
      last = await fn();
      if (last) {
        console.log(`ok: ${what}`);
        return last;
      }
    } catch (e) {
      last = String(e);
    }
    await sleep(500);
  }
  throw new Error(`not within ${seconds} s: ${what} (last: ${JSON.stringify(last)})`);
}

/** The whole desktop, where the player's own window is. */
function desktop(name) {
  const script = `Add-Type -AssemblyName System.Windows.Forms,System.Drawing
$b = [Windows.Forms.Screen]::PrimaryScreen.Bounds
$i = New-Object Drawing.Bitmap $b.Width, $b.Height
[Drawing.Graphics]::FromImage($i).CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size)
$i.Save('${join(shots, name)}')`;
  const out = spawnSync("powershell", ["-NoProfile", "-Command", script], { encoding: "utf8" });
  if (out.status !== 0) console.log(`no desktop screenshot: ${out.stderr.slice(0, 300)}`);
}

for (const [name, seconds] of [["Dune Part Two (2024)", 30], ["Gräns (2018)", 5]]) {
  execFileSync(join(app, "ffmpeg.exe"), [
    "-v", "error", "-y",
    "-f", "lavfi", "-i", `testsrc2=size=640x360:rate=25:duration=${seconds}`,
    "-f", "lavfi", "-i", `sine=frequency=440:duration=${seconds}`,
    "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac",
    join(films, `${name}.mkv`),
  ]);
}
writeFileSync(join(films, "Dune Part Two (2024).sv.srt"), "1\n00:00:00,000 --> 00:00:29,000\nHej från Kinora\n");

const child = spawn(join(app, "kinora.exe"), [], {
  env: {
    ...process.env,
    KINORA_DATA_DIR: data,
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`,
  },
  stdio: "inherit",
});
let exit = null;
child.on("exit", (code, signal) => (exit = { code, signal }));
child.on("error", (e) => (exit = { error: String(e) }));

const log = () =>
  existsSync(join(data, "logs"))
    ? readdirSync(join(data, "logs")).map((f) => readFileSync(join(data, "logs", f), "utf8")).join("\n")
    : "(no log)";

try {
  await until("the app opens its library", 60, () => {
    // Fails at once when a DLL is missing or the app crashes.
    if (exit) {
      console.log(log());
      console.error(`the app ended: ${JSON.stringify(exit)}`);
      process.exit(1);
    }
    return log().includes("library database ready");
  });
  const page = await until("the page answers", 60, async () => {
    const targets = await (await fetch(`http://127.0.0.1:${PORT}/json`)).json();
    return targets.find((t) => t.type === "page");
  });
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((ok, no) => ((ws.onopen = ok), (ws.onerror = () => no(new Error("no debugger")))));
  const waiting = new Map();
  let next = 0;
  ws.onmessage = ({ data: text }) => {
    const m = JSON.parse(text);
    waiting.get(m.id)?.(m);
    waiting.delete(m.id);
  };
  const send = (method, params = {}) =>
    new Promise((ok, no) => {
      const id = ++next;
      const timer = setTimeout(() => no(new Error(`${method} got no answer`)), 30_000);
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
  const shot = async (name) => {
    const { data: png } = await send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(shots, name), Buffer.from(png, "base64"));
  };

  await until("the interface is drawn", 60, () => evaluate(`document.querySelector("h1")?.textContent`));
  const info = await invoke("app_info");
  check(info.os === "windows", "the app says it runs on Windows", info);

  if (process.env.KINORA_UPGRADE_STEP) {
    const { upgradeStep } = await import("./upgrade-test.mjs");
    await upgradeStep(process.env.KINORA_UPGRADE_STEP, invoke, until, join(films, "Dune Part Two (2024).mkv"));
  } else {
    // A library: ffprobe reads the films and ffmpeg makes the pictures.
    const library = await invoke("create_library", { name: "Filmer", kind: "movies" });
    await invoke("add_library_folder", { libraryId: library.id, path: films });
    const items = await until("both films are in the library with length and picture", 90, async () => {
      const list = await invoke("list_items", { query: { libraryId: library.id } });
      return list.length === 2 && list.every((i) => i.runtimeMs > 0 && i.poster) && list;
    });
    const dune = items.find((i) => i.title === "Dune Part Two");
    check(dune?.year === 2024 && Math.abs(dune.runtimeMs - 30_000) < 500, "the name and length are right", items);
    await evaluate(`location.hash = "#/movies"`);
    await until("the page shows both films with their pictures", 30, () =>
      evaluate(`document.body.innerText.includes("Gräns") &&
        [...document.querySelectorAll("main img")].filter((i) => i.complete && i.naturalWidth > 0).length >= 2`),
    );
    await shot("library.png");

    // Playing it: libmpv, a window with video, sound or its absence, subtitles.
    const detail = await invoke("item_detail", { id: dune.id });
    const file = detail.files[0].path;
    check(!file.startsWith("\\\\?\\"), "the library stores a plain path", file);
    await invoke("player_open", { location: file });
    const playing = await until("the film plays", 40, async () => {
      const s = await invoke("player_state");
      return s?.position > 3 && s.hasVideo && s;
    });
    check(playing.location === file, "the player and the library name the file alike", playing.location);
    check(playing.tracks.some((t) => t.kind === "subtitle"), "the subtitle file beside it is loaded", playing.tracks);
    console.log(`   decoder: ${playing.hwdec ?? "software"}, ${playing.width}x${playing.height}`);
    desktop("playing.png");
    await evaluate(`location.hash = "#/player"`);
    await sleep(1000);
    await shot("player.png");
    await invoke("player_command", { command: { type: "seek_to", seconds: 15 } });
    await until("seeking works", 15, async () => (await invoke("player_state")).position >= 15);
    const picture = await invoke("player_screenshot", { withSubtitles: true }).catch((e) => String(e));
    console.log(`   screenshot: ${picture}`);
    await invoke("player_command", { command: { type: "stop" } });
    await until("where it stopped is remembered for the film", 15, async () => {
      const rows = await invoke("home_rows");
      return rows.continueWatching.some((i) => i.id === dune.id && i.positionMs >= 14_000);
    });
    await evaluate(`location.hash = "#/"`);
    await until("the home page offers to continue", 15, () => evaluate(`document.body.innerText.includes("Dune Part Two")`));
    await shot("home.png");
  }
  ws.close();

  // Closing the window, not killing the process.
  spawnSync("taskkill", ["/PID", String(child.pid)]);
  await until("the app closes with its window", 20, () => exit);
  check(exit.code === 0, "it ended normally", exit);
  const errors = log().split("\n").filter((l) => /\bERROR\b/.test(l));
  check(errors.length === 0, "nothing was logged as an error", errors);
} catch (e) {
  desktop("failed.png");
  // How WebView2 was started, for when its debugging port is not there.
  const list = `Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" | % CommandLine
Get-NetTCPConnection -State Listen | ? LocalPort -gt 1024 | % { "$($_.LocalAddress):$($_.LocalPort) $((Get-Process -Id $_.OwningProcess).Name)" }`;
  console.log(spawnSync("powershell", ["-NoProfile", "-Command", list], { encoding: "utf8" }).stdout);
  console.error(e);
  process.exitCode = 1;
} finally {
  if (!exit) spawnSync("taskkill", ["/F", "/T", "/PID", String(child.pid)]);
  console.log("--- log");
  console.log(log());
}
