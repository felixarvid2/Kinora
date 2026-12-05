// End-to-end test of the real app: library scan → browse → play → history.
// Drives the Tauri webview through tauri-driver (W3C WebDriver over HTTP).
// See e2e/README.md for how to run it.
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
const sid = s.sessionId;
const S = (p) => `/session/${sid}${p}`;
const exec = (script, args = []) => req("POST", S("/execute/async"), { script, args });
const invoke = (cmd, a) => exec(`const done = arguments[arguments.length-1]; window.__TAURI_INTERNALS__.invoke(arguments[0], arguments[1]).then(v => done({ok: v}), e => done({err: e}))`, [cmd, a]);
const shot = async (name) => {
  const b64 = await req("GET", S("/screenshot"));
  (await import("node:fs")).writeFileSync(`${E}/${name}.png`, Buffer.from(b64, "base64"));
};
const go = async (hash) => { await exec(`location.hash = arguments[0]; arguments[1]()`, [hash]); await sleep(1200); };
const text = () => exec(`arguments[0](document.querySelector("main").innerText)`);
const results = {};
try {
  await sleep(2500);
  const movies = await invoke("create_library", { name: "Movies", kind: "movies" });
  const tv = await invoke("create_library", { name: "TV", kind: "tv" });
  results.created = [movies, tv].map((x) => x.ok?.id ?? x.err);
  await invoke("add_library_folder", { libraryId: movies.ok.id, path: `${E}/media/Movies` });
  await invoke("add_library_folder", { libraryId: tv.ok.id, path: `${E}/media/TV` });
  for (let i = 0; i < 40; i++) {
    const r = await invoke("running_scans", {});
    if (r.ok && r.ok.length === 0 && i > 2) break;
    await sleep(500);
  }
  // Metadata lookup starts after each scan (TVmaze needs no key; movies
  // need a TMDB key, so they stay unmatched here).
  for (let i = 0; i < 120; i++) {
    const r = await invoke("running_matches", {});
    if (r.ok && r.ok.length === 0 && i > 2) break;
    await sleep(500);
  }
  await go("#/movies");
  results.moviesText = await text();
  await shot("movies");
  results.posterImgs = await exec(`arguments[0]([...document.querySelectorAll("main img")].map(i => ({src: i.src.slice(0, 60), ok: i.complete && i.naturalWidth > 0})))`);
  await go("#/tv");
  results.tvText = await text();
  const show = await invoke("list_items", { query: { kinds: ["show"] } });
  await go(`#/item/${show.ok[0].id}`);
  results.showText = await text();
  await shot("show");
  results.showPoster = await exec(`const i=document.querySelector("main img"); arguments[0](i ? {src: decodeURIComponent(i.src).split("/").slice(-3).join("/"), ok: i.complete && i.naturalWidth > 0} : null)`);
  // Fix match: the dialog searches TVmaze and lists the show.
  await exec(`document.querySelector('button[aria-label="Fix match"]').click(); arguments[0]()`);
  for (let i = 0; i < 20; i++) {
    results.fixMatchText = await exec(`const d=document.querySelector("dialog[open]"); arguments[0](d ? d.innerText : "")`);
    if (/TVmaze/i.test(results.fixMatchText)) break;
    await sleep(500);
  }
  await sleep(3000);
  results.fixMatchImages = await exec(`arguments[0]([...document.querySelectorAll("dialog[open] img")].slice(0, 3).map(i => ({src: i.src, ok: i.complete && i.naturalWidth > 0, shown: i.style.display !== "none"})))`);
  await shot("fix-match");
  await exec(`document.querySelector('dialog[open] button[aria-label="Close"]').click(); arguments[0]()`);
  const seasons = await invoke("list_items", { query: { parentId: show.ok[0].id } });
  await go(`#/item/${seasons.ok[0].id}`);
  results.seasonText = await text();
  await shot("season");
  const movie = (await invoke("list_items", { query: { kinds: ["movie"], search: "harbour" } })).ok[0];
  await go(`#/item/${movie.id}`);
  results.movieText = await text();
  await shot("movie");
  // Play from the detail page, via the real Play button.
  await exec(`const b=[...document.querySelectorAll("button")].find(b=>b.innerText.trim()==="Play"); b.click(); arguments[0](!!b)`);
  await sleep(3000);
  results.player = (await invoke("player_state", {})).ok;
  await shot("playing");
  await invoke("player_command", { command: { type: "stop" } });
  await sleep(1500);
  results.history = (await invoke("playback_history", { limit: 3 })).ok;
  // Queue: playing an episode queues the rest of the show; the 5-second
  // clip ends and the next episode starts by itself.
  const eps = (await invoke("list_items", { query: { kinds: ["episode"], sort: "number" } })).ok;
  results.queueStart = (await invoke("play_item", { id: eps[0].id, resume: false })).ok;
  await sleep(1000);
  results.queueAtStart = (await invoke("queue_state", {})).ok;
  await sleep(7000);
  results.afterEof = (await invoke("player_state", {})).ok?.location;
  results.queueAfterEof = (await invoke("queue_state", {})).ok;
  await go("#/player");
  await exec(`document.querySelector('button[aria-label="Queue"]').click(); arguments[0]()`);
  await sleep(500);
  results.queueMenuText = await exec(`const d=document.querySelector('[aria-label="Play queue"]'); arguments[0](d ? d.innerText : "")`);
  await shot("queue");
  await invoke("queue_command", { command: { type: "previous" } });
  await sleep(1500);
  results.afterPrevious = (await invoke("player_state", {})).ok?.location;
  await invoke("player_command", { command: { type: "stop" } });
  await sleep(1500);
  await go("#/");
  results.homeText = await text();
  await shot("home");
} catch (e) {
  results.error = String(e);
} finally {
  await req("DELETE", S(""));
}
if (results.error) fail(results.error);
if (!/Harbour Lights/.test(results.moviesText ?? "")) fail("movie grid did not list Harbour Lights");
if (!(results.posterImgs ?? []).length || !results.posterImgs.every((i) => i.ok)) fail("thumbnails did not load over asset://");
if (!/Northern Lights/.test(results.tvText ?? "")) fail("TV grid did not list Northern Lights");
if (!/S01E01/.test(results.seasonText ?? "")) fail("season page did not list episodes");
if (!/The Holiday/.test(results.seasonText ?? "")) fail("episode titles were not filled in from TVmaze");
if (!/2006/.test(results.showText ?? "") || !/tvmaze: 33046/.test(results.showText ?? "")) fail("show was not matched to TVmaze 33046");
if (!results.showPoster?.ok || !/artwork/.test(results.showPoster.src)) fail("downloaded show poster did not load");
if (!/Northern Lights[\s\S]*TVmaze/i.test(results.fixMatchText ?? "")) fail("fix-match dialog did not list TVmaze results");
if (!/Not matched with an online source yet/.test(results.movieText ?? "")) fail("unmatched movie lacks the match hint");
if (!results.player || results.player.idle || !results.player.position) fail("Play button did not start playback");
if (!results.history?.[0]?.itemId) fail("history entry not linked to the library item");
if (!/Continue watching/.test(results.homeText ?? "")) fail("home page lacks Continue watching");
if (results.queueAtStart?.entries?.length !== 2 || results.queueAtStart.current !== 0) fail("playing an episode did not queue the show");
if (!/S01E02/.test(results.afterEof ?? "") || results.queueAfterEof?.current !== 1) fail("queue did not advance when the episode ended");
if (!/The Holiday[\s\S]*The Driver/.test(results.queueMenuText ?? "")) fail("queue menu did not list the episodes");
if (!/S01E01/.test(results.afterPrevious ?? "")) fail("previous did not go back in the queue");
console.log(JSON.stringify(results, (k, v) => (k === "tracks" || k === "audioDevices" ? undefined : v), 1));
