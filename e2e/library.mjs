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
const SERVER_BIN_PATH = new URL("../target/debug/kinora-server", import.meta.url).pathname;
const fs0 = await import("node:fs");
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
  // WebKit can paint the route shell before it mounts the show details.
  // Read the title and poster from the same rendered page.
  for (let i = 0; i < 40; i++) {
    const detail = await exec(`const main = document.querySelector("main");
      const image = main?.querySelector("img");
      arguments[0]({
        ready: !!main?.querySelector('button[aria-label="Fix match"]') && image?.complete,
        text: main?.innerText ?? "",
        poster: image ? {src: decodeURIComponent(image.src).split("/").slice(-3).join("/"), ok: image.complete && image.naturalWidth > 0} : null
      })`);
    results.showText = detail.text;
    results.showPoster = detail.poster;
    if (detail.ready && detail.text) break;
    await sleep(200);
  }
  await shot("show");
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
  // Artwork picker: TVmaze's images for the show, the automatic poster
  // marked current; an image file replaces it and a reset brings it back.
  const showId = show.ok[0].id;
  await exec(`document.querySelector('button[aria-label="Choose artwork"]').click(); arguments[0]()`);
  for (let i = 0; i < 20; i++) {
    results.artDialogText = await exec(`const d=document.querySelector("dialog[open]"); arguments[0](d ? d.innerText : "")`);
    if (/TVmaze/.test(results.artDialogText)) break;
    await sleep(500);
  }
  await sleep(1500);
  results.artTiles = await exec(`arguments[0]([...document.querySelectorAll('dialog[open] [aria-label="Available images"] img')].map(i => i.complete && i.naturalWidth > 0))`);
  await shot("artwork-picker");
  await exec(`document.querySelector('dialog[open] button[aria-label="Close"]').click(); arguments[0]()`);
  const choices = (await invoke("artwork_choices", { itemId: showId })).ok;
  results.artChoices = { candidates: choices?.candidates.map((c) => `${c.provider}:${c.kind}`), selected: choices?.selected.map((s) => `${s.kind}:${s.source}`) };
  const fromFile = await invoke("artwork_from_file", { itemId: showId, kind: "poster", path: `${E}/media/Movies/Harbour Lights (2019)/poster.jpg` });
  results.artFromFile = fromFile.ok?.poster ?? fromFile.err;
  results.artAfterFile = (await invoke("artwork_choices", { itemId: showId })).ok?.selected.find((s) => s.kind === "poster")?.source;
  const reset = await invoke("reset_artwork", { itemId: showId, kind: "poster" });
  results.artAfterReset = { poster: reset.ok?.poster ?? reset.err, source: (await invoke("artwork_choices", { itemId: showId })).ok?.selected.find((s) => s.kind === "poster")?.source };
  results.artBadKind = (await invoke("reset_artwork", { itemId: showId, kind: "thumb" })).err ?? "accepted";
  // People and genres: TVmaze gives the cast and the genres; both link on.
  await go(`#/item/${show.ok[0].id}`);
  results.firstCast = await exec(`const a=document.querySelector('main a[href^="#/person/"]'); arguments[0](a ? a.innerText.split("\\n")[0] : null)`);
  await exec(`document.querySelector('main a[href^="#/person/"]').click(); arguments[0]()`);
  await sleep(1200);
  results.personText = await text();
  await shot("person");
  await go(`#/item/${show.ok[0].id}`);
  await exec(`[...document.querySelectorAll('main a[href*="?genre="]')].find(a=>a.innerText==="Comedy").click(); arguments[0]()`);
  await sleep(1200);
  results.genreRoute = await exec(`arguments[0](location.hash)`);
  results.genreText = await text();
  const seasons = await invoke("list_items", { query: { parentId: show.ok[0].id } });
  await go(`#/item/${seasons.ok[0].id}`);
  results.seasonText = await text();
  await shot("season");
  const movie = (await invoke("list_items", { query: { kinds: ["movie"], search: "harbour" } })).ok[0];
  results.moviePoster = movie.poster;
  // A Kodi NFO beside Paper Satellites supplies its plot, tagline, genre
  // and director.
  const paper = (await invoke("list_items", { query: { kinds: ["movie"], search: "satellites" } })).ok[0];
  const paperDetail = (await invoke("item_detail", { id: paper.id })).ok;
  results.nfo = { title: paperDetail.title, overview: paperDetail.overview, tagline: paperDetail.tagline, genres: paperDetail.genres, credits: paperDetail.credits.map((c) => `${c.role}:${c.name}`), locked: paperDetail.lockedFields };
  // Movie sets from the NFOs make a series, ordered by year.
  const series = (await invoke("list_collections", {})).ok?.find((c) => c.kind === "provider");
  results.series = series ? { name: series.name, provider: series.provider, items: (await invoke("collection", { id: series.id })).ok?.items.map((i) => i.title) } : null;
  await go(`#/item/${paper.id}`);
  results.nfoText = await text();
  await shot("nfo-movie");
  // Versions: two files of one movie. The 720p one plays by default; choose
  // the 360p one and Play uses it.
  const files = (await invoke("item_detail", { id: movie.id })).ok.files;
  results.versionHeights = files.map((f) => f.height);
  await invoke("set_preferred_file", { id: movie.id, fileId: files[1].id });
  results.preferredFirst = (await invoke("item_detail", { id: movie.id })).ok.files[0].height;
  await go(`#/item/${movie.id}`);
  results.movieText = await text();
  await shot("movie");
  // Play from the detail page, via the real Play button.
  await exec(`const b=[...document.querySelectorAll("button")].find(b=>b.innerText.trim()==="Play"); b.click(); arguments[0](!!b)`);
  for (let i = 0; i < 80; i++) {
    await sleep(200);
    results.player = (await invoke("player_state", {})).ok;
    if (results.player?.position > 0.3 && results.player.height && !results.player.idle) break;
  }
  results.playedVersion = results.player?.height;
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
  // Observe autoplay, then pause the second short clip while testing
  // its menu. A fixed delay could let both clips finish on a busy runner.
  for (let i=0; i<80; i++) {
    await sleep(200);
    results.afterEof = (await invoke("player_state", {})).ok?.location;
    results.queueAfterEof = (await invoke("queue_state", {})).ok;
    if (results.queueAfterEof?.current === 1 && results.afterEof?.includes("S01E02")) {
      await invoke("player_command", { command: { type: "pause" } });
      break;
    }
  }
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
  // Collections: create one through the UI, add a movie from its page
  // through the "Add to" menu, and check the collection page lists it.
  await go("#/collections");
  results.collectionsText = await text();
  await shot("collections");
  await exec(`[...document.querySelectorAll("button")].find(b=>b.innerText.trim()==="New collection").click(); arguments[0]()`);
  await sleep(400);
  await exec(`const i=document.querySelector('dialog[open] input[aria-label="Name"]'); const set=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value").set; set.call(i,"Harbour films"); i.dispatchEvent(new Event("input",{bubbles:true})); arguments[0]()`);
  await sleep(200);
  await exec(`[...document.querySelectorAll("dialog[open] button")].find(b=>b.innerText.trim()==="Create").click(); arguments[0]()`);
  await sleep(1200);
  results.collectionRoute = await exec(`arguments[0](location.hash)`);
  await go(`#/item/${movie.id}`);
  await exec(`document.querySelector('button[aria-label="Add to playlist or collection"]').click(); arguments[0]()`);
  await sleep(800);
  results.addMenuText = await exec(`const d=document.querySelector('[aria-label="Add to list"]'); arguments[0](d ? d.innerText : "")`);
  await shot("add-to-menu");
  await exec(`[...document.querySelectorAll('[aria-label="Add to list"] button')].find(b=>b.innerText.includes("Harbour films")).click(); arguments[0]()`);
  await sleep(800);
  await go(results.collectionRoute);
  results.collectionText = await text();
  await shot("collection");
  // Smart collection: every TV show.
  const smartColl = (await invoke("create_collection", { name: "All shows", filter: { kinds: ["show"] } })).ok;
  results.smartCollection = (await invoke("collection", { id: smartColl.id })).ok?.items.map((i) => i.title);
  // Playlists: a show expands to its episodes; a loose file and an M3U
  // round trip; a smart playlist; playing a playlist fills the queue.
  const pl = (await invoke("create_playlist", { name: "Evening" })).ok;
  await invoke("add_to_playlist", { id: pl.id, itemIds: [show.ok[0].id, movie.id] });
  await invoke("add_locations_to_playlist", { id: pl.id, entries: [{ location: `${E}/media/Movies/Paper.Satellites.2016.1080p.BluRay.x264.mkv`, title: null }] });
  let view = (await invoke("playlist", { id: pl.id })).ok;
  await invoke("move_playlist_entry", { id: pl.id, entryId: view.entries[3].id, to: 0 });
  view = (await invoke("playlist", { id: pl.id })).ok;
  results.playlistTitles = view.entries.map((e) => e.title);
  results.exported = (await invoke("export_playlist", { id: pl.id, path: `${E}/evening.m3u8` })).ok;
  results.m3u = (await import("node:fs")).readFileSync(`${E}/evening.m3u8`, "utf8");
  const imported = (await invoke("import_playlist", { path: `${E}/evening.m3u8` })).ok;
  results.imported = (await invoke("playlist", { id: imported.id })).ok?.entries.map((e) => ({ title: e.title, item: e.item?.id ?? null }));
  const smartPl = (await invoke("create_playlist", { name: "Episodes", rules: { kinds: ["episode"], sort: "number" } })).ok;
  results.smartPlaylist = (await invoke("playlist", { id: smartPl.id })).ok?.entries.map((e) => e.title);
  await go(`#/playlists/${pl.id}`);
  results.playlistText = await text();
  await shot("playlist");
  await exec(`[...document.querySelectorAll("main button")].find(b=>b.innerText.trim()==="Play").click(); arguments[0]()`);
  await sleep(2500);
  results.playlistQueue = (await invoke("queue_state", {})).ok?.entries.map((e) => e.title);
  results.playlistPlaying = (await invoke("player_state", {})).ok?.location;
  await invoke("player_command", { command: { type: "stop" } });
  await sleep(1000);
  await go("#/playlists");
  results.playlistsText = await text();
  await shot("playlists");
  // Global search from the sidebar box: results update as you type.
  await exec(`const i=document.querySelector('input[aria-label="Search all libraries"]'); i.focus(); const set=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value").set; set.call(i,"lights"); i.dispatchEvent(new Event("input",{bubbles:true})); arguments[0]()`);
  await sleep(1500);
  results.searchRoute = await exec(`arguments[0](location.hash)`);
  results.searchText = await text();
  await shot("search");
  results.searchApi = (await invoke("search", { text: "holiday" })).ok?.map((i) => `${i.kind}:${i.title}`);
  await go("#/");
  results.homeText = await text();
  await shot("home");

  // Organising: split the 360p version of Harbour Lights off through its
  // button, rescan (the split must hold), then merge it back through the
  // merge dialog. Last, move an episode to Specials and back.
  const harbour = (await invoke("list_items", { query: { kinds: ["movie"], search: "harbour" } })).ok[0];
  await go(`#/item/${harbour.id}`);
  const originalHash = await exec(`arguments[0](location.hash)`);
  await exec(`window.confirm = () => true; const card=[...document.querySelectorAll("main .rounded-2xl")].find(c => c.innerText.includes("360p.mkv")); card.querySelector('button[aria-label="Split into its own item"]').click(); arguments[0]()`);
  await sleep(1500);
  results.splitHash = { from: originalHash, to: await exec(`arguments[0](location.hash)`) };
  await invoke("scan_library", { id: results.created[0] });
  for (let i = 0; i < 40; i++) {
    const r = await invoke("running_scans", {});
    if (r.ok && r.ok.length === 0 && i > 2) break;
    await sleep(500);
  }
  const afterSplit = (await invoke("list_items", { query: { kinds: ["movie"], search: "harbour" } })).ok;
  results.afterSplit = await Promise.all(afterSplit.map(async (m) => (await invoke("item_detail", { id: m.id })).ok.files.map((f) => f.path.split("/").pop())));
  await go(`#/item/${harbour.id}`);
  await exec(`document.querySelector('button[aria-label="Merge a duplicate into this"]').click(); arguments[0]()`);
  await sleep(1200);
  results.mergeDialog = await exec(`const d=document.querySelector("dialog[open]"); arguments[0](d ? d.innerText : "")`);
  await exec(`document.querySelector('dialog[open] [aria-label="Merge candidates"] button').click(); arguments[0]()`);
  await sleep(200);
  await shot("merge");
  await exec(`[...document.querySelectorAll("dialog[open] button")].find(b => b.innerText.trim() === "Merge").click(); arguments[0]()`);
  await sleep(1500);
  results.afterMerge = (await invoke("list_items", { query: { kinds: ["movie"], search: "harbour" } })).ok.map((m) => m.id);
  results.mergedFiles = (await invoke("item_detail", { id: harbour.id })).ok.files.length;
  const ep2 = (await invoke("list_items", { query: { kinds: ["episode"], search: "driver" } })).ok[0];
  const lightsId = show.ok[0].id;
  const moved = (await invoke("move_episode", { id: ep2.id, showId: lightsId, season: 0, episode: 7 })).ok;
  results.moved = moved ? moved.ancestors.map((a) => a.title).join(" > ") + ` #${moved.episodeNumber}` : "failed";
  await invoke("move_episode", { id: ep2.id, showId: lightsId, season: 1, episode: 2 });
  results.movedBackSeasons = (await invoke("list_items", { query: { parentId: lightsId } })).ok.map((s) => `${s.kind}:${s.seasonNumber}`);

  // Network locations (only when a test SMB server is configured, see
  // scripts/samba-test-server.sh): add one through the dialog, browse it,
  // play a file through the streaming proxy and resume it by its smb://
  // address, then remove it again.
  if (process.env.KINORA_TEST_SMB) {
    const smb = process.env.KINORA_TEST_SMB.replace(/\/+$/, "");
    const user = process.env.KINORA_TEST_SMB_USER ?? "";
    const pass = process.env.KINORA_TEST_SMB_PASSWORD ?? "";
    results.smbWrongPassword = (await invoke("test_network_source", { uri: smb, username: user, password: "wrong-" + pass })).err?.message;
    await go("#/network");
    await exec(`[...document.querySelectorAll("main button")].find(b=>b.innerText.includes("Add location")).click(); arguments[0]()`);
    await sleep(400);
    const fill = (label, value) => exec(`const i=document.querySelector('dialog[open] input[aria-label="'+arguments[0]+'"]'); const set=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value").set; set.call(i,arguments[1]); i.dispatchEvent(new Event("input",{bubbles:true})); arguments[2]()`, [label, value]);
    await fill("Address", smb);
    await fill("Name", "Test NAS");
    await fill("User name", user);
    await fill("Password", pass);
    await exec(`[...document.querySelectorAll("dialog[open] button")].find(b=>b.innerText.includes("Test connection")).click(); arguments[0]()`);
    for (let i = 0; i < 20 && !/Connected|refused|cannot/.test(results.smbTestText ?? ""); i++) {
      await sleep(300);
      results.smbTestText = await exec(`const s=document.querySelector('dialog[open] [role="status"]'); arguments[0](s ? s.innerText : "")`);
    }
    await shot("network-add");
    await exec(`[...document.querySelectorAll("dialog[open] button")].find(b=>b.innerText.trim()==="Save").click(); arguments[0]()`);
    await sleep(2000);
    results.smbRoute = await exec(`arguments[0](location.hash)`);
    results.smbTopText = await text();
    const clickEntry = (name) => exec(`const b=[...document.querySelectorAll('main [aria-label="Folder contents"] button')].find(b=>b.innerText.startsWith(arguments[0])); if (b) b.click(); arguments[1](!!b)`, [name]);
    await clickEntry("Movies");
    await sleep(1200);
    await clickEntry("Harbour Lights (2019)");
    await sleep(1200);
    results.smbFolderText = await text();
    await shot("network-browse");
    await clickEntry("Harbour Lights (2019).mkv");
    for (let i = 0; i < 30; i++) {
      results.smbPlayer = (await invoke("player_state", {})).ok;
      if (results.smbPlayer?.duration && results.smbPlayer.position > 0.3) break;
      await sleep(300);
    }
    results.smbRouteAfterPlay = await exec(`arguments[0](location.hash)`);
    const smbLocation = results.smbPlayer?.location;
    await invoke("player_command", { command: { type: "seek_to", seconds: results.smbPlayer.duration * 0.4 } });
    await sleep(1500);
    await invoke("player_command", { command: { type: "stop" } });
    await sleep(1500);
    results.smbHistory = (await invoke("playback_history", { limit: 1 })).ok?.[0];
    results.smbResume = (await invoke("player_open", { location: smbLocation })).ok;
    await sleep(1500);
    results.smbResumedAt = (await invoke("player_state", {})).ok?.position;
    await invoke("player_command", { command: { type: "stop" } });
    // A library on the share: added from the folder listing, scanned
    // through the stream proxy, NFO files and poster.jpg read from the
    // mirror, and played from the library.
    const waitScans = async () => {
      for (let i = 0; i < 60; i++) {
        const r = await invoke("running_scans", {});
        if (r.ok && r.ok.length === 0 && i > 2) break;
        await sleep(500);
      }
    };
    const sourceId = results.smbRoute.split("/").pop();
    await go(`#/network/${sourceId}?path=Movies`);
    await exec(`[...document.querySelectorAll("main button")].find(b=>b.innerText.includes("Add to library")).click(); arguments[0]()`);
    await sleep(500);
    await exec(`const s=document.querySelector('dialog[open] select[aria-label="Library"]'); const set=Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype,"value").set; set.call(s,"new"); s.dispatchEvent(new Event("change",{bubbles:true})); arguments[0]()`);
    await sleep(300);
    await exec(`const i=document.querySelector('dialog[open] input[aria-label="Library name"]'); const set=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value").set; set.call(i,"Share films"); i.dispatchEvent(new Event("input",{bubbles:true})); arguments[0]()`);
    await shot("network-add-to-library");
    await exec(`[...document.querySelectorAll("dialog[open] button")].find(b=>b.innerText.trim()==="Add folder").click(); arguments[0]()`);
    await sleep(2000);
    await waitScans();
    const shareLib = (await invoke("list_libraries", {})).ok.find((l) => l.name === "Share films");
    results.smbLibraryFolders = shareLib?.folders.map((f) => f.path);
    const shareItems = (await invoke("list_items", { query: { libraryId: shareLib.id, kinds: ["movie"] } })).ok ?? [];
    results.smbLibraryItems = shareItems.map((i) => `${i.title}|${i.missing}|${(i.poster ?? "").split("/").slice(0, 3).join("/")}`).sort();
    const paperShare = shareItems.find((i) => /Paper/.test(i.title));
    const paperDetailShare = paperShare && (await invoke("item_detail", { id: paperShare.id })).ok;
    results.smbLibraryNfo = paperDetailShare?.overview;
    results.smbLibraryFile = paperDetailShare?.files?.[0] && { path: paperDetailShare.files[0].path, durationMs: paperDetailShare.files[0].durationMs, height: paperDetailShare.files[0].height };
    await go("#/settings/libraries");
    results.smbSettingsText = await text();
    await shot("network-library-settings");
    await invoke("play_item", { id: paperShare.id, resume: false });
    for (let i = 0; i < 30; i++) {
      results.smbLibraryPlayer = (await invoke("player_state", {})).ok;
      if (results.smbLibraryPlayer?.duration && results.smbLibraryPlayer.position > 0.3) break;
      await sleep(300);
    }
    await invoke("player_command", { command: { type: "stop" } });
    await sleep(800);
    // The password is in the keychain, not in Kinora's files or logs.
    const fs = await import("node:fs");
    const walk = (d) => fs.readdirSync(d, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(`${d}/${e.name}`) : [`${d}/${e.name}`]));
    results.smbPasswordInFiles = walk(`${E}/data`).filter((f) => fs.readFileSync(f).includes(Buffer.from(pass)));
    const { execFileSync } = await import("node:child_process");
    const secrets = () => { try { return execFileSync("secret-tool", ["search", "--all", "service", "Kinora"], { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] }); } catch (e) { return `error: ${e.stderr || e.message}`; } };
    results.smbKeychainBefore = /secret = /.test(secrets());
    const sources = (await invoke("network_sources", {})).ok;
    results.smbSources = sources;
    await invoke("remove_network_source", { id: sources[0].id });
    results.smbKeychainAfter = /secret = /.test(secrets());
    results.smbSourcesAfter = (await invoke("network_sources", {})).ok?.length;
    // Without its location the share cannot be read: a rescan keeps the
    // items (with their metadata) and marks them missing.
    await invoke("scan_library", { id: shareLib.id });
    await waitScans();
    results.smbOffline = ((await invoke("list_items", { query: { libraryId: shareLib.id, kinds: ["movie"] } })).ok ?? []).map((i) => `${i.title}|${i.missing}|${!!i.overview || !!i.poster}`).sort();
  }

  // WebDAV (when a test server is configured, see
  // scripts/webdav-test-server.sh): save a location, play a file from the
  // folder listing and resume it, and scan a library on it.
  if (process.env.KINORA_TEST_DAV) {
    const dav = process.env.KINORA_TEST_DAV.replace(/\/+$/, "");
    const user = process.env.KINORA_TEST_DAV_USER ?? "";
    const pass = process.env.KINORA_TEST_DAV_PASSWORD ?? "";
    results.davWrong = (await invoke("test_network_source", { uri: dav, username: user, password: "x" + pass })).err?.message;
    const added = await invoke("add_network_source", { name: "Test WebDAV", uri: dav, username: user, password: pass });
    results.davSource = added.ok ?? added.err;
    const davId = added.ok?.id;
    await go(`#/network/${davId}?path=${encodeURIComponent("Movies/Harbour Lights (2019)")}`);
    results.davFolderText = await text();
    await shot("webdav-browse");
    await exec(`const b=[...document.querySelectorAll('main [aria-label="Folder contents"] button')].find(b=>b.innerText.startsWith("Harbour Lights (2019).mkv")); if (b) b.click(); arguments[0](!!b)`);
    for (let i = 0; i < 30; i++) {
      results.davPlayer = (await invoke("player_state", {})).ok;
      if (results.davPlayer?.duration && results.davPlayer.position > 0.3) break;
      await sleep(300);
    }
    const davLocation = results.davPlayer?.location;
    await invoke("player_command", { command: { type: "seek_to", seconds: (results.davPlayer?.duration ?? 8) * 0.5 } });
    await sleep(1500);
    await invoke("player_command", { command: { type: "stop" } });
    await sleep(1500);
    results.davResume = (await invoke("player_open", { location: davLocation })).ok;
    await sleep(1200);
    await invoke("player_command", { command: { type: "stop" } });
    const davLib = (await invoke("create_library", { name: "WebDAV films", kind: "movies" })).ok;
    results.davFolder = (await invoke("add_library_folder", { libraryId: davLib.id, path: `${dav}/Movies` })).ok?.path;
    for (let i = 0; i < 60; i++) {
      const r = await invoke("running_scans", {});
      if (r.ok && r.ok.length === 0 && i > 2) break;
      await sleep(500);
    }
    const davItems = (await invoke("list_items", { query: { libraryId: davLib.id, kinds: ["movie"] } })).ok ?? [];
    results.davItems = davItems.map((i) => `${i.title}|${i.missing}|${(i.poster ?? "").split("/").slice(0, 3).join("/")}|${!!i.overview}`).sort();
    const fs = await import("node:fs");
    const walk = (d) => fs.readdirSync(d, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(`${d}/${e.name}`) : [`${d}/${e.name}`]));
    results.davPasswordInFiles = walk(`${E}/data`).filter((f) => fs.readFileSync(f).includes(Buffer.from(pass)));
    await invoke("remove_network_source", { id: davId });
  }

  // Kinora server (when target/debug/kinora-server is built): the server
  // runs over this app's own data folder, the app signs in to it through
  // the Network page, browses its films with posters and plays one over
  // HTTP with the token, and progress lands on the server.
  const SERVER_BIN = SERVER_BIN_PATH;
  if (fs0.existsSync(SERVER_BIN)) {
    const { spawn, spawnSync } = await import("node:child_process");
    const pass = "e2e server password";
    const add = spawnSync(SERVER_BIN, ["--data-dir", `${E}/data`, "add-user", "e2e", "--password-stdin"], { input: `${pass}\n` });
    results.serverUser = add.status;
    const server = spawn(SERVER_BIN, ["--data-dir", `${E}/data`, "serve", "--bind", "127.0.0.1:18686"], { stdio: "ignore" });
    try {
      for (let i = 0; i < 40; i++) {
        if (await fetch("http://127.0.0.1:18686/api/health").then((r) => r.ok, () => false)) break;
        await sleep(250);
      }
      await go("#/network");
      const click = (sel, txt) => exec(`const b=[...document.querySelectorAll(arguments[0])].find(b=>b.innerText.trim()===arguments[1]); if (b) b.click(); arguments[2](!!b)`, [sel, txt]);
      const fill = (label, value) => exec(`const i=document.querySelector('dialog[open] input[aria-label="'+arguments[0]+'"]'); const set=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value").set; set.call(i, arguments[1]); i.dispatchEvent(new Event("input",{bubbles:true})); arguments[2]()`, [label, value]);
      // Wait for the lazy route, then for the modal to acquire focus.
      // A slow render must not drop the initial click.
      for (let i = 0; i < 50; i++) {
        if (await click("main button", "Add server")) break;
        await sleep(200);
      }
      for (let i = 0; i < 50; i++) {
        if (await exec(`arguments[0](!!document.querySelector('dialog[open] input[aria-label="Server address"]'))`)) break;
        await sleep(200);
        if (i === 49) {
          await shot("server-dialog-missing");
          throw new Error("The Add server dialog did not open");
        }
      }
      await fill("Server address", "127.0.0.1:18686");
      await fill("Server name", "E2E server");
      await fill("User name", "e2e");
      await fill("Password", "wrong password");
      await click("dialog[open] button", "Sign in");
      // Hashing the wrong password can take longer on a busy runner. The
      // Sign in button is disabled until that reply arrives.
      for (let i = 0; i < 80; i++) {
        await sleep(200);
        results.serverWrong = await exec(`const a=document.querySelector('dialog[open] [role="alert"]'); arguments[0](a ? a.innerText : "")`);
        if (results.serverWrong) break;
      }
      await fill("Password", pass);
      await click("dialog[open] button", "Sign in");
      for (let i = 0; i < 20; i++) {
        await sleep(400);
        if ((await exec(`arguments[0](location.hash)`)).startsWith("#/remote/")) break;
      }
      results.serverHash = await exec(`arguments[0](location.hash)`);
      for (let i = 0; i < 30; i++) {
        results.serverText = await text();
        // The Network page's recent streams also name the film: wait for the server page.
        if (/signed in as e2e[\s\S]*Harbour Lights/.test(results.serverText)) break;
        await sleep(400);
      }
      await sleep(800);
      results.serverPosters = await exec(`arguments[0]([...document.querySelectorAll("main img")].map(i => ({src: decodeURIComponent(i.src).split("/").slice(-4).join("/"), ok: i.complete && i.naturalWidth > 0})))`);
      await shot("server-browse");
      // The show opens to its seasons.
      await exec(`const c=[...document.querySelectorAll('main [aria-label="Kinora servers"], main button')].find(b=>b.innerText.trim()==="TV"); if (c) c.click(); arguments[0]()`);
      await sleep(1500);
      results.serverTvText = await text();
      const servers = (await invoke("remote_servers", {})).ok ?? [];
      results.serverSaved = servers.map((x) => `${x.name}|${x.url}|${x.username}`);
      const remoteId = servers[0]?.id;
      // Play the film from its card.
      await go(`#/remote/${remoteId}`);
      await sleep(1500);
      results.serverPlayClicked = await exec(`const b=[...document.querySelectorAll('main button[aria-label^="Play Harbour Lights"]')][0]; if (b) b.click(); arguments[0](!!b)`);
      for (let i = 0; i < 30; i++) {
        results.serverPlayer = (await invoke("player_state", {})).ok;
        if (results.serverPlayer?.duration && results.serverPlayer.position > 0.3) break;
        await sleep(300);
      }
      await shot("server-player");
      await invoke("player_command", { command: { type: "seek_to", seconds: (results.serverPlayer?.duration ?? 8) * 0.5 } });
      await sleep(1500);
      await invoke("player_command", { command: { type: "stop" } });
      await sleep(2000);
      // The server's own view of the item, with the app's token.
      const item = Number(/\/api\/items\/(\d+)\/stream$/.exec(results.serverPlayer?.location ?? "")?.[1]);
      results.serverItem = (await invoke("remote_item", { id: remoteId, item })).ok;
      results.serverAnon = await fetch(`http://127.0.0.1:18686/api/items/${item}/stream`).then((r) => r.status, (e) => String(e));
      const walk = (d) => fs0.readdirSync(d, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(`${d}/${e.name}`) : [`${d}/${e.name}`]));
      results.serverPasswordInFiles = walk(`${E}/data`).filter((f) => fs0.readFileSync(f).includes(Buffer.from(pass)));
      // Stream at 480p: the server transcodes from the resume point, and
      // the player shows film time and the film's length.
      results.serverResumeMs = (await invoke("remote_item", { id: remoteId, item })).ok?.positionMs;
      await go(`#/remote/${remoteId}`);
      await sleep(1200);
      results.nowPlayingForUser = (await invoke("remote_now_playing", { id: remoteId })).ok;
      results.nowPlayingShown = await exec(`arguments[0](!!document.querySelector('ul[aria-label="Playing now"]'))`);
      results.qualityOptions = await exec(`const s=document.querySelector('select[aria-label="Streaming quality"]'); arguments[0](s ? [...s.options].map(o=>o.text) : null)`);
      await exec(`const s=document.querySelector('select[aria-label="Streaming quality"]'); const set=Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype,'value').set; set.call(s,'480'); s.dispatchEvent(new Event('change',{bubbles:true})); arguments[0]()`);
      await sleep(800);
      results.qualitySaved = ((await invoke("remote_servers", {})).ok ?? [])[0]?.streamMaxHeight;
      await exec(`const b=[...document.querySelectorAll('main button[aria-label^="Play Harbour Lights"]')][0]; if (b) b.click(); arguments[0](!!b)`);
      results.hlsFirst = null;
      for (let i = 0; i < 60; i++) {
        const st = (await invoke("player_state", {})).ok;
        if (st?.position > 0 && st?.height && results.hlsFirst == null) results.hlsFirst = st;
        results.hlsPlayer = st;
        if (st?.position > 0 && st?.height && st.position > (results.hlsFirst?.position ?? 0) + 0.5) break;
        await sleep(250);
      }
      // Only a second of this eight-second fixture may remain. Keep
      // the session alive while the driver takes the screenshot.
      await invoke("player_command", { command: { type: "pause" } });
      await shot("server-hls");
      // Seeking back before the point the stream started at restarts it
      // there; the play stays one history entry.
      const hlsLocation = results.hlsPlayer?.location;
      const historyBefore = ((await invoke("playback_history", {})).ok ?? []).filter((h) => h.location === hlsLocation).length;
      results.hlsSeek = await invoke("player_command", { command: { type: "seek_to", seconds: 1.0 } });
      results.hlsAfterSeek = null;
      for (let i = 0; i < 60; i++) {
        await sleep(250);
        const st = (await invoke("player_state", {})).ok;
        if (st?.location === hlsLocation && st?.height && st.position > 0 && st.position < (results.hlsFirst?.position ?? 0) - 0.5) {
          results.hlsAfterSeek = st;
          break;
        }
      }
      await sleep(1500);
      results.hlsHistoryAdded = ((await invoke("playback_history", {})).ok ?? []).filter((h) => h.location === hlsLocation).length - historyBefore;
      await invoke("player_command", { command: { type: "stop" } });
      await sleep(1000);
      await invoke("set_remote_stream_quality", { id: remoteId, maxHeight: null });
      // Download the film through its panel, then play the copy.
      await go(`#/remote/${remoteId}?library=${(await invoke("remote_libraries", { id: remoteId })).ok?.[0]?.id}&item=${item}`);
      await sleep(1200);
      results.downloadClicked = await click("main button", "Download");
      await sleep(300);
      results.downloadMenu = await exec(`const m=[...document.querySelectorAll('main [role="menuitemradio"]')].map(b=>b.innerText.split("\\n")[0]); arguments[0](m)`);
      await exec(`const b=[...document.querySelectorAll('main [role="menuitemradio"]')].find(b=>b.innerText.startsWith("Original file")); if (b) b.click(); arguments[0]()`);
      for (let i = 0; i < 60; i++) {
        results.download = ((await invoke("downloads", {})).ok ?? [])[0];
        if (results.download?.status === "done" || results.download?.status === "failed") break;
        await sleep(250);
      }
      await go("#/downloads");
      results.downloadsText = await text();
      await shot("downloads");
      const film = `${E}/data/${results.download?.path}`;
      results.downloadSize = fs0.existsSync(film) ? fs0.statSync(film).size : null;
      results.fixtureSizes = fs0.readdirSync(`${E}/media/Movies/Harbour Lights (2019)`).filter((f) => f.endsWith(".mkv")).map((f) => fs0.statSync(`${E}/media/Movies/Harbour Lights (2019)/${f}`).size);
      await click("main button", "Play");
      for (let i = 0; i < 30; i++) {
        results.downloadPlayer = (await invoke("player_state", {})).ok;
        if (results.downloadPlayer?.duration && results.downloadPlayer.position > 0.3) break;
        await sleep(300);
      }
      await invoke("player_command", { command: { type: "stop" } });
      await sleep(1000);
      await go("#/downloads");
      await exec(`window.confirm = () => true; const b=document.querySelector('main li button[aria-label^="Remove Harbour Lights"]'); if (b) b.click(); arguments[0]()`);
      await sleep(1000);
      results.downloadsAfterRemove = (await invoke("downloads", {})).ok?.length;
      results.downloadFileLeft = fs0.existsSync(film);
      // A smaller copy, transcoded by the server.
      await go(`#/remote/${remoteId}?library=${(await invoke("remote_libraries", { id: remoteId })).ok?.[0]?.id}&item=${item}`);
      await sleep(1200);
      await click("main button", "Download");
      await sleep(300);
      await exec(`const b=[...document.querySelectorAll('main [role="menuitemradio"]')].find(b=>b.innerText.startsWith("480p")); if (b) b.click(); arguments[0]()`);
      for (let i = 0; i < 240; i++) {
        results.smallDownload = ((await invoke("downloads", {})).ok ?? [])[0];
        if (results.smallDownload?.status === "done" || results.smallDownload?.status === "failed") break;
        await sleep(250);
      }
      const small = `${E}/data/${results.smallDownload?.path}`;
      if (fs0.existsSync(small)) {
        const { spawnSync: run } = await import("node:child_process");
        results.smallProbe = run("ffprobe", ["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=height:format=format_name", "-of", "csv=p=0", small]).stdout.toString().trim().split("\n");
      }
      await invoke("remove_download", { id: results.smallDownload?.id });
      await invoke("remove_remote_server", { id: remoteId });
      results.serverAfterRemove = (await invoke("remote_servers", {})).ok?.length;
      results.serverCacheLeft = fs0.existsSync(`${E}/data/cache/remote/${remoteId}`);
    } finally {
      server.kill();
    }
  }

  // DLNA (when a test server runs, see scripts/dlna-test-server.sh): the
  // Network page finds it, its folders are browsed, and a file plays under
  // the server's title and resumes by its URL.
  if (process.env.KINORA_TEST_DLNA) {
    await go("#/network");
    let found = false;
    for (let i = 0; i < 40 && !found; i++) {
      found = await exec(`const a=[...document.querySelectorAll('main [aria-label="Media servers"] a')].find(a=>a.innerText.includes("Kinora Test DLNA")); if (a) a.click(); arguments[0](!!a)`);
      if (!found) await sleep(250);
    }
    results.dlnaFound = found;
    await sleep(800);
    const open = async (prefix) => {
      for (let i = 0; i < 30; i++) {
        const ok = await exec(`const b=[...document.querySelectorAll('main [aria-label="Folder contents"] button')].find(b=>b.innerText.startsWith(${JSON.stringify(prefix)})); if (b) b.click(); arguments[0](!!b)`);
        if (ok) return true;
        await sleep(250);
      }
      return false;
    };
    results.dlnaOpened = [await open("Browse Folders"), await open("Movies")];
    await sleep(600);
    results.dlnaMoviesText = await text();
    results.dlnaOpened.push(await open("Harbour Lights (2019)\n"));
    await sleep(600);
    results.dlnaFolderText = await text();
    await shot("dlna-browse");
    // The full-size film (the one without "- 360p").
    results.dlnaOpened.push(await exec(`const b=[...document.querySelectorAll('main [aria-label="Folder contents"] button')].find(b=>b.innerText.startsWith("Harbour Lights (2019)\\n")); if (b) b.click(); arguments[0](!!b)`));
    for (let i = 0; i < 30; i++) {
      results.dlnaPlayer = (await invoke("player_state", {})).ok;
      if (results.dlnaPlayer?.duration && results.dlnaPlayer.position > 0.3) break;
      await sleep(300);
    }
    await shot("dlna-player");
    const dlnaLocation = results.dlnaPlayer?.location;
    results.dlnaQueue = (await invoke("queue_state", {})).ok?.entries?.map((e) => e.title);
    await invoke("player_command", { command: { type: "seek_to", seconds: (results.dlnaPlayer?.duration ?? 8) * 0.5 } });
    await sleep(1500);
    await invoke("player_command", { command: { type: "stop" } });
    await sleep(1500);
    results.dlnaHistory = ((await invoke("playback_history", { limit: 5 })).ok ?? []).find((h) => h.location === dlnaLocation)?.title;
    results.dlnaResume = (await invoke("player_open", { location: dlnaLocation })).ok;
    await sleep(1200);
    await invoke("player_command", { command: { type: "stop" } });
    results.dlnaMissing = (await invoke("browse_media_server", { location: "http://127.0.0.1:1/rootDesc.xml", id: "0" })).err?.message;
  }
  // Plugins: the manifest is shown before anything runs, the plugin is
  // installed with nothing granted, and its answers join "Fix match".
  await go("#/plugins");
  await sleep(800);
  results.pluginsEmpty = await text();
  results.pluginOffer = (await invoke("inspect_plugin", { path: `${E}/plugin` })).ok;
  results.pluginBadGrant = (await invoke("install_plugin", { path: `${E}/plugin`, id: "org.kinora.e2e", granted: ["network:elsewhere.example.org"] })).err?.message;
  results.pluginWrongId = (await invoke("install_plugin", { path: `${E}/plugin`, id: "org.kinora.other", granted: [] })).err?.message;
  results.pluginBadRemove = (await invoke("remove_plugin", { id: "../org.kinora.e2e" })).err?.message;
  results.pluginInstalled = (await invoke("install_plugin", { path: `${E}/plugin`, id: "org.kinora.e2e", granted: [] })).ok;
  results.pluginFiles = fs0.readdirSync(`${E}/data/plugins/org.kinora.e2e`).sort();
  await go("#/");
  await go("#/plugins");
  await sleep(800);
  results.pluginsText = await text();
  await shot("plugins");
  const harbourItem = (await invoke("list_items", { query: { kinds: ["movie"], search: "harbour" } })).ok?.[0];
  // Without a TMDB key films have no built-in provider: matching asks the
  // plugin, and its candidate scores well enough to be applied.
  results.pluginAutoMatch = harbourItem && (await invoke("refresh_item_metadata", { itemId: harbourItem.id }));
  results.pluginAutoDetail = harbourItem && (await invoke("item_detail", { id: harbourItem.id })).ok;
  const found = (await invoke("search_metadata", { itemId: harbourItem?.id, query: "Harbour Lights Redux", year: 2016 })).ok ?? [];
  results.pluginCandidate = found.find((c) => c.provider === "plugin:org.kinora.e2e");
  results.pluginApplied = (await invoke("apply_match", { itemId: harbourItem?.id, provider: "plugin:org.kinora.e2e", providerId: results.pluginCandidate?.id ?? "?" })).ok;
  // A refresh asks the plugin again and keeps the user's choice.
  results.pluginRefreshed = await invoke("refresh_item_metadata", { itemId: harbourItem?.id });
  results.pluginAfterRefresh = (await invoke("item_detail", { id: harbourItem?.id })).ok;
  // Turned off, it is not asked; removed, its folder is gone.
  await exec(`const b=document.querySelector('li[aria-label="Echo films"] [role="switch"]'); if (b) b.click(); arguments[0](!!b)`);
  await sleep(800);
  results.pluginAfterOff = ((await invoke("list_plugins", {})).ok ?? [])[0];
  results.pluginSearchOff = ((await invoke("search_metadata", { itemId: harbourItem?.id, query: "Harbour Lights Redux", year: 2016 })).ok ?? []).filter((c) => c.provider.startsWith("plugin:")).length;
  results.pluginRemoved = await invoke("remove_plugin", { id: "org.kinora.e2e" });
  results.pluginFolderLeft = fs0.existsSync(`${E}/data/plugins/org.kinora.e2e`);
  // Watch history exported as CSV and JSON; a backup staged for restore
  // and cancelled (restoring itself happens at the next start).
  results.historyCsvCount = (await invoke("export_history", { destination: `${E}/history.csv` })).ok;
  results.historyCsv = fs0.existsSync(`${E}/history.csv`) ? fs0.readFileSync(`${E}/history.csv`, "utf8").split("\r\n") : [];
  results.historyJsonCount = (await invoke("export_history", { destination: `${E}/history.json` })).ok;
  results.historyJson = fs0.existsSync(`${E}/history.json`) ? JSON.parse(fs0.readFileSync(`${E}/history.json`, "utf8")) : null;
  const backupPath = (await invoke("backup_database", {})).ok;
  results.restoreJunk = (await invoke("restore_database", { path: `${E}/history.csv` })).err?.message;
  results.restoreStaged = (await invoke("restore_database", { path: backupPath })).ok;
  results.restorePending = (await invoke("restore_status", {})).ok;
  await go("#/settings/data");
  await sleep(800);
  results.dataText = await text();
  await shot("settings-data");
  await exec(`const b=[...document.querySelectorAll('main button')].find(b=>b.innerText.trim()==="Cancel restore"); if (b) b.click(); arguments[0](!!b)`);
  await sleep(500);
  results.restoreAfterCancel = (await invoke("restore_status", {})).ok;
  results.restoreFileLeft = fs0.existsSync(`${E}/data/library.db.restore`);
  // The interface in Swedish, chosen in Settings, and back to English.
  await go("#/settings/interface");
  await sleep(800);
  const chooseLanguage = (value) => exec(`const s=[...document.querySelectorAll('select')].find(s=>[...s.options].some(o=>o.value==="sv")); if (!s) return arguments[1](false); const set=Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype,'value').set; set.call(s,arguments[0]); s.dispatchEvent(new Event('change',{bubbles:true})); arguments[1](true)`, [value]);
  results.languageChosen = await chooseLanguage("sv");
  await sleep(1200);
  results.swedishSidebar = await exec(`arguments[0](document.querySelector('nav').innerText)`);
  results.swedishLang = await exec(`arguments[0](document.documentElement.lang)`);
  results.swedishSaved = (await invoke("get_settings", {})).ok?.interface?.language;
  await go("#/movies");
  await sleep(1000);
  results.swedishMovies = await text();
  await shot("swedish-movies");
  await go("#/settings/interface");
  await sleep(800);
  await chooseLanguage("en");
  await sleep(1200);
  results.englishSidebar = await exec(`arguments[0](document.querySelector('nav').innerText)`);
  // Accessibility: axe-core on pages with real content, in both themes.
  const axeSource = fs0.readFileSync(new URL("../node_modules/axe-core/axe.min.js", import.meta.url), "utf8");
  // Sent as the WebDriver script itself, not eval'd in the page: a release
  // build's CSP forbids eval (the dev server sends no CSP).
  results.axeLoaded = await exec(`try { ${axeSource}\n; arguments[0](typeof window.axe === "object") } catch (e) { arguments[0](String(e)) }`);
  // The film with two versions, so its page has the version list and its
  // accent-coloured badges.
  const someMovie = ((await invoke("list_items", { query: { kinds: ["movie"], libraryId: movies.ok.id } })).ok ?? []).find((i) => i.id === movie.id) ?? ((await invoke("list_items", { query: { kinds: ["movie"] } })).ok ?? [])[0];
  const someShow = ((await invoke("list_items", { query: { kinds: ["show"] } })).ok ?? [])[0];
  results.axe = {};
  for (const theme of ["dark", "light"]) {
    for (const route of ["#/", "#/movies", "#/tv", `#/item/${someMovie?.id}`, `#/item/${someShow?.id}`, "#/search?q=Harbour", "#/collections", "#/playlists", "#/network", "#/plugins", "#/settings/libraries"]) {
      await go(route);
      results.axe[`${theme} ${route}`] = await exec(`document.documentElement.classList.remove("dark","light"); document.documentElement.classList.add(arguments[0]); setTimeout(() => axe.run(document, { resultTypes: ["violations"] }).then((r) => arguments[1](r.violations.map((v) => ({ id: v.id, impact: v.impact, nodes: v.nodes.slice(0, 3).map((n) => n.html.slice(0, 160)) })))).catch((e) => arguments[1](String(e))), 300)`, [theme]);
    }
  }
  await exec(`document.documentElement.classList.remove("light"); document.documentElement.classList.add("dark"); arguments[0]()`);
  // Keyboard: every Tab stop shows where focus is and has a name.
  const tab = () => req("POST", S("/actions"), { actions: [{ type: "key", id: "keyboard", actions: [{ type: "keyDown", value: "\uE004" }, { type: "keyUp", value: "\uE004" }] }] });
  results.keyboard = {};
  for (const route of ["#/movies", `#/item/${someMovie?.id}`, "#/settings/playback"]) {
    await go(route);
    await exec(`document.activeElement?.blur(); arguments[0]()`);
    const stops = [];
    for (let i = 0; i < 40; i++) {
      await tab();
      stops.push(await exec(`const el = document.activeElement; if (!el || el === document.body) return arguments[0](null);
        const cs = getComputedStyle(el);
        const probe = document.createElement("div"); probe.style.color = "var(--k-accent)"; document.body.appendChild(probe); const accent = getComputedStyle(probe).color; probe.remove();
        const ring = (cs.outlineStyle !== "none" && parseFloat(cs.outlineWidth) > 0) || cs.boxShadow !== "none" || cs.borderTopColor === accent;
        const name = (el.getAttribute("aria-label") || el.innerText || el.title || el.placeholder || el.querySelector("img")?.alt || (el.labels?.[0]?.innerText) || "").trim();
        arguments[0]({ el: el.tagName.toLowerCase() + ":" + name.slice(0, 40), ring, named: name.length > 0 })`));
    }
    results.keyboard[route] = stops;
  }
  // A large library comes in pages: 550 more films, written straight into
  // the database, then the grid shows 200, more as it scrolls, and the count.
  const movieLibs = ((await invoke("list_libraries", {})).ok ?? []).filter((l) => l.kind === "movies").map((l) => l.id);
  (await import("node:child_process")).execFileSync("python3", ["-c", `
import sqlite3, sys
db = sqlite3.connect(sys.argv[1], timeout=30)
db.executemany("INSERT INTO media_items (library_id, kind, title, sort_title, added_at, updated_at) VALUES (?, 'movie', ?, ?, 1, 1)",
               [(int(sys.argv[2]), f"Extra film {n:03}", f"extra film {n:03}") for n in range(550)])
db.commit()`, `${E}/data/library.db`, String(movieLibs[0])]);
  results.pagedTotal = (await invoke("count_items", { query: { kinds: ["movie"], libraryIds: movieLibs } })).ok;
  await go("#/settings");
  await go("#/movies");
  await sleep(800);
  const cards = () => exec(`arguments[0](new Set([...document.querySelectorAll('main a[href^="#/item/"]')].map((a) => a.getAttribute("href"))).size)`);
  // The grid is windowed: only the rows near the viewport are in the page,
  // so the number of cards stays small however far it is scrolled.
  const showing = () => exec(`arguments[0]([...document.querySelectorAll('main span')].map((e) => e.innerText).find((x) => /^Showing \\d+ of \\d+$/.test(x)) ?? "")`);
  const shownTitles = () => exec(`arguments[0]([...document.querySelectorAll('main a[href^="#/item/"] [title]')].map((e) => e.getAttribute("title")))`);
  results.pagedHeader = await exec(`arguments[0](document.querySelector("main header, main h1")?.parentElement?.innerText ?? "")`);
  results.pagedFirst = await showing();
  results.pagedCards = [await cards()];
  const scrollToEnd = () => exec(`const b=[...document.querySelectorAll('main button')].find((b)=>b.innerText.trim()==="Load more"); if (b) b.scrollIntoView(); arguments[0](!!b)`);
  await scrollToEnd();
  for (let i=0; i<50; i++) {
    await sleep(200);
    results.pagedSecond = await showing();
    if (results.pagedSecond !== results.pagedFirst) break;
  }
  results.pagedCards.push(await cards());
  for (let i = 0; i < 3; i++) { await scrollToEnd(); await sleep(1500); results.pagedCards.push(await cards()); }
  results.pagedMoreLeft = await exec(`arguments[0]([...document.querySelectorAll('main button')].some((b)=>b.innerText.trim()==="Load more"))`);
  await exec(`const m=document.querySelector("main"); m.scrollTop = m.scrollHeight; arguments[0]()`);
  await sleep(600);
  const byTitle = { kinds: ["movie"], libraryIds: movieLibs, sort: "title", limit: 1 };
  results.pagedLastTitle = (await invoke("list_items", { query: { ...byTitle, offset: results.pagedTotal - 1 } })).ok?.[0]?.title;
  results.pagedFirstTitle = (await invoke("list_items", { query: { ...byTitle, offset: 0 } })).ok?.[0]?.title;
  results.pagedAtEnd = await shownTitles();
  results.pagedCards.push(await cards());
  // Focusing the last card in the page (as Tab does) brings in the next rows.
  await exec(`const m=document.querySelector("main"); m.scrollTop = 0; arguments[0]()`);
  await sleep(600);
  results.pagedAtTop = await shownTitles();
  const lastBefore = results.pagedAtTop.at(-1);
  await exec(`[...document.querySelectorAll('main a[href^="#/item/"]')].at(-1).focus(); arguments[0]()`);
  await sleep(600);
  results.pagedAfterFocus = await shownTitles();
  results.pagedFocusKept = await exec(`arguments[0](document.activeElement?.querySelector("[title]")?.getAttribute("title") ?? "")`);
  results.pagedFocusLast = lastBefore;
  // The same films through a Kinora server, which sends pages of 500.
  if (fs0.existsSync(SERVER_BIN_PATH)) {
    const { spawn } = await import("node:child_process");
    const server = spawn(SERVER_BIN_PATH, ["--data-dir", `${E}/data`, "serve", "--bind", "127.0.0.1:18687"], { stdio: "ignore" });
    try {
      for (let i = 0; i < 40; i++) {
        if (await fetch("http://127.0.0.1:18687/api/health").then((r) => r.ok, () => false)) break;
        await sleep(250);
      }
      const added = (await invoke("add_remote_server", { name: "Paging server", address: "127.0.0.1:18687", username: "e2e", password: "e2e server password" })).ok;
      const lib = ((await invoke("remote_libraries", { id: added?.id })).ok ?? []).find((l) => l.kind === "movies");
      results.remoteExpected = (await invoke("count_items", { query: { kinds: ["movie", "video"], libraryIds: [lib?.id] } })).ok;
      await go(`#/remote/${added?.id}?library=${lib?.id}`);
      await sleep(1500);
      const remoteCards = () => exec(`arguments[0](new Set([...document.querySelectorAll('main a[href*="item="]')].map((a) => a.getAttribute("href"))).size)`);
      results.remotePagedFirst = await remoteCards();
      results.remoteShowing = await exec(`arguments[0]([...document.querySelectorAll('main span')].map((e) => e.innerText).find((x) => /^Showing \\d+ of \\d+$/.test(x)) ?? "")`);
      await exec(`const b=[...document.querySelectorAll('main button')].find((b)=>b.innerText.trim()==="Load more"); if (b) b.click(); arguments[0](!!b)`);
      await sleep(2000);
      results.remotePagedAll = await remoteCards();
      results.remoteMoreLeft = await exec(`arguments[0]([...document.querySelectorAll('main button')].some((b)=>b.innerText.trim()==="Load more"))`);
      await invoke("remove_remote_server", { id: added?.id });
    } finally {
      server.kill();
    }
  }
  // Smart lists stop at 1000 items but say how many match: 500 more films
  // take the movies past that.
  (await import("node:child_process")).execFileSync("python3", ["-c", `
import sqlite3, sys
db = sqlite3.connect(sys.argv[1], timeout=30)
db.executemany("INSERT INTO media_items (library_id, kind, title, sort_title, added_at, updated_at) VALUES (?, 'movie', ?, ?, 1, 1)",
               [(int(sys.argv[2]), f"Capped film {n:03}", f"capped film {n:03}") for n in range(500)])
db.commit()`, `${E}/data/library.db`, String(movieLibs[0])]);
  results.cappedTotal = (await invoke("count_items", { query: { kinds: ["movie"] } })).ok;
  const everything = (await invoke("create_collection", { name: "Every film", filter: { kinds: ["movie"], sort: "title" } })).ok;
  results.cappedSummary = (await invoke("list_collections", {})).ok?.find((c) => c.id === everything?.id)?.itemCount;
  await go(`#/collections/${everything?.id}`);
  await sleep(1500);
  results.cappedNote = await exec(`arguments[0](document.querySelector('main [role="note"]')?.innerText ?? "")`);
  // Windowed: few cards in the page, and scrolling brings in the end.
  results.cappedCards = await cards();
  results.cappedFirstShown = await exec(`arguments[0](document.querySelector('main a[href^="#/item/"] [title]')?.getAttribute("title"))`);
  await exec(`const m=document.querySelector("main"); m.scrollTop = m.scrollHeight; arguments[0]()`);
  await sleep(600);
  results.cappedEnd = await exec(`arguments[0]([...document.querySelectorAll('main a[href^="#/item/"] [title]')].map((e) => e.getAttribute("title")))`);
  const everyPlaylist = (await invoke("create_playlist", { name: "Every film", rules: { kinds: ["movie"], sort: "title" } })).ok;
  await go(`#/playlists/${everyPlaylist?.id}`);
  await sleep(1500);
  results.cappedPlaylistNote = await exec(`arguments[0](document.querySelector('main [role="note"]')?.innerText ?? "")`);
  results.cappedPlaylistRows = await exec(`arguments[0](document.querySelectorAll('main ol[aria-label="Playlist entries"] > li').length)`);
  // A subtitle plugin: found from the player's subtitle menu, its file
  // checked, saved and loaded into the player.
  {
    const { spawn } = await import("node:child_process");
    const web = spawn("python3", ["-m", "http.server", "18691", "--bind", "127.0.0.1", "--directory", `${E}/subs`], { stdio: "ignore" });
    try {
      results.subPlugin = (await invoke("install_plugin", { path: `${E}/subplugin`, id: "org.kinora.e2e-subs", granted: ["network:127.0.0.1:18691"] })).ok;
      const film = (await invoke("list_items", { query: { kinds: ["movie"], search: "harbour", libraryId: movies.ok.id } })).ok?.[0];
      await invoke("play_item", { id: film?.id, resume: false });
      await sleep(1500);
      await invoke("player_command", { command: { type: "pause" } });
      results.subQuery = (await invoke("subtitle_query", {})).ok;
      results.subFilm = film && { title: film.title, year: film.year };
      await go("#/player");
      await exec(`document.querySelector('main button[aria-label="Subtitles"]').click(); arguments[0]()`);
      await sleep(400);
      await exec(`[...document.querySelectorAll('[role="dialog"] button, [role="dialog"] [role="menuitem"]')].find((b) => b.innerText.trim() === "Find subtitles…").click(); arguments[0]()`);
      await sleep(1500);
      results.subDialogFirst = await exec(`arguments[0](document.querySelector("dialog[open]")?.innerText ?? "")`);
      // Real file names and language labels reach the subtitle picker.
      // No server URL or API key should ever be sent as a title.
      results.subRows = await exec(`arguments[0]([...document.querySelectorAll('dialog[open] ul[aria-label="Subtitles found"] > li')].map((li) => li.innerText.replace(/\\s+/g, " ").trim()))`);
      await exec(`[...document.querySelectorAll('dialog[open] button')].find((b) => (b.getAttribute("aria-label") ?? "").startsWith("Load Good")).click(); arguments[0]()`);
      await sleep(2500);
      results.subDialogClosed = await exec(`arguments[0](!document.querySelector("dialog[open]"))`);
      const state = (await invoke("player_state", {})).ok;
      results.subTracks = (state?.tracks ?? []).filter((t) => t.kind === "subtitle");
      results.subFiles = fs0.existsSync(`${E}/data/cache/subtitles`) ? fs0.readdirSync(`${E}/data/cache/subtitles`) : [];
      // A file that is not a subtitle is refused, whatever the plugin says.
      const plugin = "org.kinora.e2e-subs";
      const target = { location: state.location, secondary: false };
      const found = (await invoke("search_plugin_subtitles", { plugin, query: results.subQuery })).ok ?? [];
      const page = found.find((x) => x.name === "Not a subtitle");
      results.subPageRefused = (await invoke("load_plugin_subtitle", { plugin, target, id: page?.id ?? "?" })).err?.message;
      results.subNotOffered = (await invoke("load_plugin_subtitle", { plugin, target, id: "http://127.0.0.1:18691/other.srt" })).err?.message;
      await invoke("player_command", { command: { type: "stop" } });
      // Played again, the downloaded subtitle is there without a search.
      await sleep(500);
      await invoke("play_item", { id: film?.id, resume: false });
      await sleep(2000);
      results.subReplayTracks = ((await invoke("player_state", {})).ok?.tracks ?? []).filter((t) => t.kind === "subtitle");
      await invoke("player_command", { command: { type: "stop" } });
      await invoke("remove_plugin", { id: "org.kinora.e2e-subs" });
    } finally {
      web.kill();
    }
  }
  // An item action plugin: its actions on a film's page, a message shown,
  // and a link opened (by the stand-in xdg-open) only after the user agreed.
  {
    results.actPlugin = (await invoke("install_plugin", { path: `${E}/actionplugin`, id: "org.kinora.e2e-actions", granted: [] })).ok;
    const film = (await invoke("list_items", { query: { kinds: ["movie"], search: "harbour", libraryId: movies.ok.id } })).ok?.[0];
    results.actFilm = film?.title;
    await go(`#/item/${film?.id}`);
    await sleep(1500);
    const menu = async () => {
      await exec(`document.querySelector('main button[aria-label="Plugin actions"]').click(); arguments[0]()`);
      await sleep(400);
    };
    const choose = async (label) => {
      await menu();
      await exec(`[...document.querySelectorAll('[role="menu"] [role="menuitem"]')].find((b) => b.innerText.startsWith(arguments[0])).click(); arguments[1]()`, [label]);
      await sleep(1500);
    };
    await menu();
    results.actMenu = await exec(`arguments[0]([...document.querySelectorAll('[role="menu"] [role="menuitem"]')].map((b) => b.innerText.replace(/\\s+/g, " ").trim()))`);
    await exec(`document.querySelector('main button[aria-label="Plugin actions"]').click(); arguments[0]()`);
    const dialog = () => exec(`arguments[0](document.querySelector("dialog[open]")?.innerText ?? "")`);
    const press = (label) => exec(`[...document.querySelectorAll("dialog[open] button")].find((b) => b.innerText.trim() === arguments[0]).click(); arguments[1]()`, [label]);
    const opened = () => (fs0.existsSync(`${E}/opened.txt`) ? fs0.readFileSync(`${E}/opened.txt`, "utf8").trim().split("\n") : []);
    await choose("Say what this is");
    results.actMessage = await dialog();
    await press("OK");
    await choose("Open on Example Wiki");
    results.actAsk = await dialog();
    results.actOpenedBefore = opened();
    await press("Cancel");
    await sleep(500);
    results.actOpenedAfterCancel = opened();
    await choose("Open on Example Wiki");
    results.actAddress = await exec(`arguments[0](document.querySelector('dialog[open] [aria-label="Address"]')?.innerText ?? "")`);
    await press("Open link");
    await sleep(1500);
    results.actOpened = opened();
    // Only a link an action just returned opens, and only once.
    results.actReopen = (await invoke("open_plugin_link", { url: results.actAddress })).err?.message;
    results.actOther = (await invoke("open_plugin_link", { url: "https://example.org/" })).err?.message;
    results.actBadLink = (await invoke("run_plugin_item_action", { plugin: "org.kinora.e2e-actions", id: "bad-link", itemId: film?.id })).err?.message;
    results.actNotOffered = (await invoke("run_plugin_item_action", { plugin: "org.kinora.e2e-actions", id: "secret", itemId: film?.id })).err?.message;
    await invoke("remove_plugin", { id: "org.kinora.e2e-actions" });
    await go("#/settings");
    await go(`#/item/${film?.id}`);
    await sleep(1200);
    results.actGone = await exec(`arguments[0](!document.querySelector('main button[aria-label="Plugin actions"]'))`);
  }
  // Search shows the best 24 per kind, and says how many match in all.
  await go("#/search?q=capped");
  await sleep(800);
  const searchCards = () => exec(`arguments[0](new Set([...document.querySelectorAll('main a[href^="#/item/"]')].map(a=>a.href)).size)`);
  results.searchCapped = {
    header: await exec(`arguments[0](document.querySelector("main h1")?.parentElement?.innerText ?? "")`),
    cards: await searchCards(),
  };
  await exec(`const b=[...document.querySelectorAll("main button")].find(b=>b.innerText.trim()==="Show more"); b?.click(); arguments[0]()`);
  for (let i=0; i<30; i++) {
    await sleep(200);
    results.searchCapped.more = await searchCards();
    if (results.searchCapped.more === 48) break;
  }
} catch (e) {
  results.error = String(e);
} finally {
  await req("DELETE", S(""));
}
if (results.error) fail(results.error);
if (!/Harbour Lights/.test(results.moviesText ?? "")) fail("movie grid did not list Harbour Lights");
if (results.splitHash?.from === results.splitHash?.to || results.afterSplit?.length !== 2 || !results.afterSplit.some((f) => f.length === 1 && /360p/.test(f[0]))) fail("splitting a version off did not hold after a rescan");
if (!/Merge a duplicate/.test(results.mergeDialog ?? "") || results.afterMerge?.length !== 1 || results.mergedFiles !== 2) fail("merging the split item back did not work");
if (results.moved !== "Northern Lights > Specials #7" || results.movedBackSeasons?.join() !== "season:1") fail("moving an episode did not work");
if (!/Sky Stories[\s\S]*Series from NFO files/.test(results.collectionsText ?? "")) fail("collections page did not show the series");
if (results.series?.name !== "Sky Stories" || results.series?.provider !== "nfo" || results.series?.items?.join("|") !== "Paper Satellites|Harbour Lights") fail("the movie set did not become a series ordered by year");
if (!/Current/.test(results.artDialogText ?? "") || !/chosen by you|from TVmaze/.test(results.artDialogText ?? "") || !results.artTiles?.length || !results.artTiles.every(Boolean)) fail("artwork picker did not show TVmaze images");
if (!results.artChoices?.candidates?.includes("tvmaze:poster") || !results.artChoices?.selected?.includes("poster:tvmaze")) fail("artwork choices are wrong");
if (!/-user-/.test(results.artFromFile ?? "") || results.artAfterFile !== "user") fail("artwork from a file was not used");
if (results.artAfterReset?.source !== "tvmaze" || /-user-/.test(results.artAfterReset?.poster ?? "")) fail("resetting artwork did not bring the automatic poster back");
if (results.artBadKind === "accepted") fail("an unpickable artwork kind was accepted");
if (results.nfo?.overview !== "Two amateur astronomers build a satellite out of paper & glue." || results.nfo?.tagline !== "Hand-folded orbit" || results.nfo?.genres?.join() !== "Kitchen-sink Science" || !results.nfo?.credits?.includes("director:Ada Folder") || !results.nfo?.locked?.includes("overview")) fail("NFO metadata was not applied");
if (!/paper & glue/.test(results.nfoText ?? "") || !/Ada Folder/.test(results.nfoText ?? "")) fail("detail page did not show NFO metadata");
if (!(results.posterImgs ?? []).length || !results.posterImgs.every((i) => i.ok)) fail("thumbnails did not load over asset://");
if (!/Northern Lights/.test(results.tvText ?? "")) fail("TV grid did not list Northern Lights");
if (!/S01E01/.test(results.seasonText ?? "")) fail("season page did not list episodes");
if (!/The Holiday/.test(results.seasonText ?? "")) fail("episode titles were not filled in from TVmaze");
if (!/2006/.test(results.showText ?? "") || !/tvmaze: 33046/.test(results.showText ?? "")) fail("show was not matched to TVmaze 33046");
if (!results.showPoster?.ok || !/artwork/.test(results.showPoster.src)) fail("downloaded show poster did not load");
if (!/Northern Lights[\s\S]*TVmaze/i.test(results.fixMatchText ?? "")) fail("fix-match dialog did not list TVmaze results");
if (!/Not matched with an online source yet/.test(results.movieText ?? "")) fail("unmatched movie lacks the match hint");
if (!/^cache\/artwork\/local\/\d+-poster\.jpg$/.test(results.moviePoster ?? "")) fail("poster.jpg next to the movie was not used");
if (!results.player || results.player.idle || !results.player.position) fail("Play button did not start playback");
if (!results.history?.[0]?.itemId) fail("history entry not linked to the library item");
if (!/Continue watching/.test(results.homeText ?? "")) fail("home page lacks Continue watching");
if (results.queueAtStart?.entries?.length !== 2 || results.queueAtStart.current !== 0) fail("playing an episode did not queue the show");
if (!/S01E02/.test(results.afterEof ?? "") || results.queueAfterEof?.current !== 1) fail("queue did not advance when the episode ended");
if (!/The Holiday[\s\S]*The Driver/.test(results.queueMenuText ?? "")) fail("queue menu did not list the episodes");
if (!/S01E01/.test(results.afterPrevious ?? "")) fail("previous did not go back in the queue");
if (!/#\/collections\/\d+/.test(results.collectionRoute ?? "")) fail("creating a collection did not open it");
if (!/Harbour films/.test(results.addMenuText ?? "")) fail("Add-to menu did not list the collection");
if (!/Harbour Lights/.test(results.collectionText ?? "")) fail("collection page did not list the added movie");
if (JSON.stringify(results.smartCollection) !== JSON.stringify(["Northern Lights"])) fail("smart collection did not select the show");
if (results.playlistTitles?.length !== 4 || !/Paper.Satellites/.test(results.playlistTitles[0]) || results.playlistTitles[1] !== "The Holiday") fail("playlist entries or move are wrong");
if (results.exported !== 4 || !/^#EXTM3U/.test(results.m3u ?? "") || !/#EXTINF:\d+,Northern Lights · S01E01 - The Holiday|#EXTINF:\d+,The Holiday/.test(results.m3u ?? "")) fail("M3U export is wrong");
if (results.imported?.length !== 4 || results.imported.filter((e) => e.item).length !== 4) fail("M3U import did not map paths back to library items");
if (JSON.stringify(results.smartPlaylist) !== JSON.stringify(["The Holiday", "The Driver"])) fail("smart playlist rules did not apply");
if (!/Evening[\s\S]*The Holiday/.test(results.playlistText ?? "")) fail("playlist page did not list entries");
if (results.playlistQueue?.length !== 4 || !/Paper\.Satellites/.test(results.playlistPlaying ?? "")) fail("playing a playlist did not queue it in order");
if (!/Evening/.test(results.playlistsText ?? "") || !/Episodes/.test(results.playlistsText ?? "")) fail("playlists page did not list the playlists");
if (!/#\/search\?q=lights/.test(results.searchRoute ?? "") || !/Movies[\s\S]*Harbour Lights/.test(results.searchText ?? "") || !/TV shows[\s\S]*Northern Lights/.test(results.searchText ?? "")) fail("global search did not find movies and shows");
if (JSON.stringify(results.searchApi) !== JSON.stringify(["episode:The Holiday"])) fail("search did not find the episode by title");
if (!results.firstCast || !results.personText?.includes(results.firstCast) || !/Northern Lights/.test(results.personText)) fail("person page did not open from the cast list");
if (!/#\/tv\?genre=Comedy/.test(results.genreRoute ?? "") || !/Northern Lights/.test(results.genreText ?? "")) fail("genre link did not filter the TV grid");
if (JSON.stringify(results.versionHeights) !== "[720,360]" || results.preferredFirst !== 360) fail("versions were not listed or the choice was not kept");
if (results.playedVersion !== 360) fail("Play did not use the chosen version");
if (process.env.KINORA_TEST_SMB) {
  if (!/refused the user name or password/.test(results.smbWrongPassword ?? "")) fail("a wrong SMB password was not reported as such");
  if (!/^Connected\. The folder has \d+ entr/.test(results.smbTestText ?? "")) fail("Test connection in the dialog did not connect");
  if (!/^#\/network\/\d+$/.test(results.smbRoute ?? "") || !/Test NAS[\s\S]*Movies/.test(results.smbTopText ?? "")) fail("saving the location did not open its folder listing");
  if (!/Harbour Lights \(2019\)\.mkv/.test(results.smbFolderText ?? "") || !/Play folder/.test(results.smbFolderText ?? "")) fail("browsing into the share did not list the movie");
  if (results.smbRouteAfterPlay !== "#/player" || !/^smb:\/\/.+\/Movies\/Harbour Lights \(2019\)\/Harbour Lights \(2019\)\.mkv$/.test(results.smbPlayer?.location ?? "") || !(results.smbPlayer?.position > 0)) fail("a file on the share did not play under its smb:// address");
  if (results.smbHistory?.location !== results.smbPlayer?.location) fail("history did not record the smb:// address");
  if (!(results.smbResume?.start > 0) || !(results.smbResumedAt > 0.3 * (results.smbPlayer?.duration ?? 0))) fail("reopening the smb:// address did not resume");
  if (results.smbPasswordInFiles?.length !== 0) fail(`the SMB password was written to ${results.smbPasswordInFiles}`);
  if (results.smbKeychainBefore !== true || results.smbKeychainAfter !== false) fail("the password was not kept in, or not removed from, the keychain");
  if (results.smbSources?.[0]?.credentialRef !== undefined || results.smbSourcesAfter !== 0) fail("network sources leaked the keychain reference or were not removed");
  if (results.smbLibraryFolders?.join() !== `${process.env.KINORA_TEST_SMB.replace(/\/+$/, "")}/Movies`) fail("Add to library did not add the share folder");
  if (results.smbLibraryItems?.length !== 2 || !results.smbLibraryItems.some((i) => /^Harbour Lights\|false\|cache\/artwork\/local$/.test(i)) || !results.smbLibraryItems.some((i) => /^Paper Satellites\|false/.test(i))) fail(`the share library did not list both movies with the local poster: ${results.smbLibraryItems}`);
  if (results.smbLibraryNfo !== "Two amateur astronomers build a satellite out of paper & glue.") fail("the NFO file on the share was not applied");
  if (!/^smb:\/\/.+\/Movies\/Paper\.Satellites/.test(results.smbLibraryFile?.path ?? "") || !(results.smbLibraryFile?.durationMs > 0) || !(results.smbLibraryFile?.height > 0)) fail("files on the share were not probed");
  if (!/smb:\/\/.+\/Movies/.test(results.smbSettingsText ?? "")) fail("settings did not list the network folder");
  if (!/^smb:\/\/.+Paper\.Satellites/.test(results.smbLibraryPlayer?.location ?? "") || !(results.smbLibraryPlayer?.position > 0)) fail("an item in the share library did not play");
  if (results.smbOffline?.length !== 2 || !results.smbOffline.every((i) => /\|true\|true$/.test(i))) fail(`an unreachable share did not keep its items as missing: ${results.smbOffline}`);
}
if (process.env.KINORA_TEST_DAV) {
  const dav = process.env.KINORA_TEST_DAV.replace(/\/+$/, "");
  if (!/refused the user name or password/.test(results.davWrong ?? "")) fail("a wrong WebDAV password was not reported as such");
  if (results.davSource?.kind !== "webdav" || results.davSource?.uri !== dav) fail(`the WebDAV location was not saved: ${JSON.stringify(results.davSource)}`);
  if (!/Harbour Lights \(2019\)\.mkv[\s\S]*poster\.jpg/.test(results.davFolderText ?? "")) fail("the WebDAV folder listing is wrong");
  if (results.davPlayer?.location !== `${dav}/Movies/Harbour Lights (2019)/Harbour Lights (2019).mkv` || !(results.davPlayer?.position > 0)) fail("a WebDAV file did not play under its address");
  if (!(results.davResume?.start > 0)) fail("reopening a WebDAV file did not resume");
  if (results.davFolder !== `${dav}/Movies`) fail("the WebDAV folder was not added to a library");
  if (results.davItems?.length !== 2 || !results.davItems.some((i) => /^Harbour Lights\|false\|cache\/artwork\/local\|/.test(i)) || !results.davItems.some((i) => /^Paper Satellites\|false\|.*\|true$/.test(i))) fail(`the WebDAV library is wrong: ${results.davItems}`);
  if (results.davPasswordInFiles?.length !== 0) fail(`the WebDAV password was written to ${results.davPasswordInFiles}`);
}
if (results.serverUser !== undefined) {
  if (results.serverUser !== 0) fail("kinora-server add-user failed");
  if (!/no longer accepts|refused|wrong/i.test(results.serverWrong ?? "")) fail(`a wrong server password was not reported: ${results.serverWrong}`);
  if (!/^#\/remote\/\d+/.test(results.serverHash ?? "")) fail("signing in did not open the server page");
  if (results.serverSaved?.join() !== "E2E server|http://127.0.0.1:18686|e2e") fail(`the server was not saved: ${results.serverSaved}`);
  if (!/Movies[\s\S]*Harbour Lights[\s\S]*Paper Satellites/.test(results.serverText ?? "")) fail("the server's film library was not listed");
  if (!results.serverPosters?.some((p) => /^cache\/remote\/\d+\//.test(p.src) && p.ok)) fail(`no cached server poster was shown: ${JSON.stringify(results.serverPosters)}`);
  if (!/Northern Lights/.test(results.serverTvText ?? "")) fail("the server's TV library was not listed");
  if (!results.serverPlayClicked) fail("the play button on the server's film was not found");
  if (!/^http:\/\/127\.0\.0\.1:18686\/api\/items\/\d+\/stream$/.test(results.serverPlayer?.location ?? "") || !(results.serverPlayer?.position > 0)) fail(`a film from the server did not play: ${results.serverPlayer?.location}`);
  if (results.serverPlayer?.mediaTitle !== "Harbour Lights") fail(`the player did not show the server's title: ${results.serverPlayer?.mediaTitle}`);
  if (!(results.serverItem?.positionMs > 0)) fail(`progress did not reach the server: ${JSON.stringify(results.serverItem?.positionMs)}`);
  if (results.serverAnon !== 401) fail(`the server streamed without a token: ${results.serverAnon}`);
  if (results.serverPasswordInFiles?.length !== 0) fail(`the server password was written to ${results.serverPasswordInFiles}`);
  if (results.qualityOptions?.join() !== "Original quality,Stream at 1080p,Stream at 720p,Stream at 480p") fail(`the streaming choices are wrong: ${results.qualityOptions}`);
  if (results.nowPlayingForUser !== null || results.nowPlayingShown !== false) fail(`what is playing was shown to an account that is not an administrator: ${JSON.stringify(results.nowPlayingForUser)} ${results.nowPlayingShown}`);
  if (results.qualitySaved !== 480) fail(`the streaming quality was not saved: ${results.qualitySaved}`);
  if (results.hlsPlayer?.height !== 480 || !/^http:\/\/127\.0\.0\.1:18686\/api\/items\/\d+\/stream$/.test(results.hlsPlayer?.location ?? "")) fail(`the film did not stream at 480p: ${JSON.stringify(results.hlsPlayer)}`);
  if (results.hlsSeek?.err || !(results.hlsAfterSeek?.position >= 0.5 && results.hlsAfterSeek.position < 3.5) || results.hlsAfterSeek?.height !== 480 || results.hlsAfterSeek?.duration < 7) fail(`seeking back before the stream's start did not restart it: ${JSON.stringify({ seek: results.hlsSeek, st: results.hlsAfterSeek && { position: results.hlsAfterSeek.position, height: results.hlsAfterSeek.height, duration: results.hlsAfterSeek.duration } })}`);
  if (results.hlsHistoryAdded !== 0) fail(`restarting the stream added history entries: ${results.hlsHistoryAdded}`);
  if (!(results.hlsFirst?.position >= results.serverResumeMs / 1000 - 4.5) || !(results.hlsFirst?.position > 1)) fail(`the stream did not start at the resume point in film time: ${results.hlsFirst?.position} vs ${results.serverResumeMs} ms`);
  if (!(Math.abs((results.hlsPlayer?.duration ?? 0) - 8) < 1)) fail(`the stream did not report the film's length: ${results.hlsPlayer?.duration}`);
  if (!results.downloadClicked || results.download?.status !== "done") fail(`downloading from the server did not finish: ${JSON.stringify(results.download)}`);
  if (!results.fixtureSizes?.includes(results.downloadSize) || results.download?.receivedBytes !== results.downloadSize) fail(`the downloaded copy is not the film: ${results.downloadSize} vs ${results.fixtureSizes}`);
  if (!/Harbour Lights[\s\S]*E2E server/.test(results.downloadsText ?? "")) fail("the Downloads page did not list the copy");
  if (!(results.downloadPlayer?.location ?? "").includes("/downloads/") || !(results.downloadPlayer?.position > 0)) fail(`the downloaded copy did not play: ${results.downloadPlayer?.location}`);
  if (results.downloadsAfterRemove !== 0 || results.downloadFileLeft) fail("removing the download left it behind");
  if (results.downloadMenu?.join() !== "Original file,1080p,720p,480p") fail(`the download menu is wrong: ${results.downloadMenu}`);
  if (results.smallDownload?.status !== "done" || results.smallDownload?.maxHeight !== 480 || !/-480p\.mp4$/.test(results.smallDownload?.path ?? "")) fail(`the 480p download did not finish: ${JSON.stringify(results.smallDownload)}`);
  if (!results.smallProbe?.some((l) => /^480/.test(l)) || !results.smallProbe?.some((l) => /mp4/.test(l))) fail(`the 480p copy is not a 480p MP4: ${results.smallProbe}`);
  if (results.serverAfterRemove !== 0 || results.serverCacheLeft) fail("removing the server left it or its posters behind");
}
if (process.env.KINORA_TEST_DLNA) {
  if (!results.dlnaFound) fail("the Network page did not find the DLNA server");
  if (!results.dlnaOpened?.every(Boolean)) fail(`DLNA folders could not be opened: ${results.dlnaOpened}`);
  if (!/Harbour Lights \(2019\)[\s\S]*Paper/.test(results.dlnaMoviesText ?? "")) fail("the DLNA Movies folder listing is wrong");
  if (!/Harbour Lights \(2019\) - 360p/.test(results.dlnaFolderText ?? "")) fail("the DLNA film folder listing is wrong");
  if (!/^http:\/\/[^/]+:8200\/MediaItems\//.test(results.dlnaPlayer?.location ?? "") || !(results.dlnaPlayer?.position > 0)) fail(`a DLNA file did not play: ${JSON.stringify(results.dlnaPlayer?.location)}`);
  if (results.dlnaPlayer?.mediaTitle !== "Harbour Lights (2019)") fail(`the player did not show the server's title: ${results.dlnaPlayer?.mediaTitle}`);
  if (results.dlnaQueue?.length !== 2 || results.dlnaQueue[0] !== "Harbour Lights (2019)") fail(`playing from a DLNA folder did not queue it: ${results.dlnaQueue}`);
  if (results.dlnaHistory !== "Harbour Lights (2019)") fail(`history did not keep the server's title: ${results.dlnaHistory}`);
  if (!(results.dlnaResume?.start > 0)) fail("reopening a DLNA file did not resume");
  if (!results.dlnaMissing) fail("an unreachable media server did not report an error");
}
if (!(results.historyCsvCount > 3) || results.historyCsv[0] !== "started,ended,title,location,position_seconds,duration_seconds,completed" || results.historyCsv.filter((l) => l).length !== results.historyCsvCount + 1 || !results.historyCsv.some((l) => /"Harbour Lights/.test(l))) fail(`the history CSV is wrong: ${results.historyCsvCount} ${results.historyCsv?.slice(0, 3)}`);
if (results.historyJsonCount !== results.historyCsvCount || results.historyJson?.length !== results.historyJsonCount) fail(`the history JSON is wrong: ${results.historyJsonCount}`);
if (!results.restoreJunk || !(results.restoreStaged > 0) || results.restorePending?.pending !== true) fail(`staging a restore failed: ${results.restoreJunk} ${results.restoreStaged} ${JSON.stringify(results.restorePending)}`);
if (!/Restore from a backup[\s\S]*replaces your library when Kinora restarts[\s\S]*Cancel restore[\s\S]*Restart now[\s\S]*Export watch history/.test(results.dataText ?? "")) fail(`the data settings are wrong: ${results.dataText}`);
if (results.restoreAfterCancel?.pending !== false || results.restoreFileLeft) fail("cancelling the restore left it staged");
if (!results.languageChosen || results.swedishSaved !== "sv" || results.swedishLang !== "sv" || !/Filmer[\s\S]*Tv-serier[\s\S]*Samlingar[\s\S]*Inställningar/.test(results.swedishSidebar ?? "")) fail(`the interface did not switch to Swedish: ${JSON.stringify({ saved: results.swedishSaved, lang: results.swedishLang, nav: results.swedishSidebar })}`);
if (fs0.existsSync(SERVER_BIN_PATH) && results.remoteShowing !== `Showing 500 of ${results.remoteExpected}`) fail(`the server's grid did not show its total: ${JSON.stringify(results.remoteShowing)}`);
if (fs0.existsSync(SERVER_BIN_PATH) && (!(results.remotePagedFirst > 0 && results.remotePagedFirst < 150) || !(results.remoteExpected > 500) || !(results.remotePagedAll > 0 && results.remotePagedAll < 150) || results.remoteMoreLeft)) fail(`the server's films did not page: ${results.remotePagedFirst} → ${results.remotePagedAll} of ${results.remoteExpected}, more left ${results.remoteMoreLeft}`);
if (!(results.cappedTotal > 1000) || results.cappedSummary !== results.cappedTotal || !(results.cappedCards > 0 && results.cappedCards < 150) || !results.cappedEnd?.length || results.cappedEnd.includes(results.cappedFirstShown) || !results.cappedNote.includes(`Showing the first 1000 of ${results.cappedTotal}`)) fail(`the capped smart collection did not say so: ${results.cappedSummary} of ${results.cappedTotal}, ${results.cappedCards} cards, note ${JSON.stringify(results.cappedNote)}`);
if (results.subPlugin?.status !== "running" || results.subPlugin?.kind !== "subtitle-provider") fail(`the subtitle plugin was not installed: ${JSON.stringify(results.subPlugin)}`);
if (!results.subFilm?.title || results.subQuery?.title !== results.subFilm.title || results.subQuery?.year !== results.subFilm.year || !/^Harbour Lights \(2019\)/.test(results.subQuery?.fileName ?? "")) fail(`the subtitle search did not describe what plays: ${JSON.stringify(results.subQuery)}`);
if (!/Find subtitles/.test(results.subDialogFirst ?? "")) fail(`the Find subtitles dialog did not open: ${JSON.stringify(results.subDialogFirst)}`);
if (results.subRows?.length !== 6 || !/^English Good for Harbour Lights/i.test(results.subRows[0] ?? "") || !/Test subtitles · SRT/.test(results.subRows[0] ?? "")) fail(`the dialog did not list the plugin's subtitles: ${JSON.stringify(results.subRows)}`);
if (!results.subDialogClosed || !results.subTracks?.some((t) => t.external && t.selected) || !results.subFiles?.some((f) => /^org\.kinora\.e2e-subs-[0-9a-f]{16}\.[a-z-]+\.srt$/.test(f))) fail(`the chosen subtitle was not loaded: closed ${results.subDialogClosed}, tracks ${JSON.stringify(results.subTracks)}, files ${JSON.stringify(results.subFiles)}`);
if (results.subReplayTracks?.filter((t) => t.external).length !== 1) fail(`the downloaded subtitle was not loaded again: ${JSON.stringify(results.subReplayTracks)}`);
if (results.actPlugin?.status !== "running" || results.actPlugin?.kind !== "item-actions") fail(`the action plugin was not installed: ${JSON.stringify(results.actPlugin)}`);
if (JSON.stringify(results.actMenu) !== JSON.stringify(["Open on Example Wiki Test actions", "Say what this is Test actions", "Bad link Test actions", "Link with a user name Test actions", "Fail Test actions"])) fail(`the plugin's actions were not listed: ${JSON.stringify(results.actMenu)}`);
if (!results.actMessage?.includes(`${results.actFilm} is a movie from`)) fail(`the action's message was not shown: ${JSON.stringify(results.actMessage)}`);
const wiki = `https://wiki.example.org/${(results.actFilm ?? "").replace(/[^A-Za-z0-9]/g, "_")}?imdb=`;
if (!/Open this link\?/.test(results.actAsk ?? "") || !results.actAsk?.includes(wiki) || results.actOpenedBefore?.length || results.actOpenedAfterCancel?.length) fail(`the link was not asked about first: ${JSON.stringify(results.actAsk)}, opened ${JSON.stringify(results.actOpenedBefore)} / ${JSON.stringify(results.actOpenedAfterCancel)}`);
if (results.actOpened?.length !== 1 || results.actOpened[0] !== results.actAddress || !results.actAddress.startsWith(wiki)) fail(`the agreed link was not opened: ${JSON.stringify(results.actOpened)} vs ${results.actAddress}`);
if (!/did not come from a plugin action/.test(results.actReopen ?? "") || !/did not come from a plugin action/.test(results.actOther ?? "") || !/not a web page/.test(results.actBadLink ?? "") || !/not offered/.test(results.actNotOffered ?? "") || !results.actGone) fail(`a plugin link or action was not refused: ${results.actReopen} / ${results.actOther} / ${results.actBadLink} / ${results.actNotOffered} / gone ${results.actGone}`);
if (!/not a srt subtitle/.test(results.subPageRefused ?? "") || !/not offered/.test(results.subNotOffered ?? "")) fail(`a bad subtitle was loaded: ${results.subPageRefused} / ${results.subNotOffered}`);
if (!/\b500 matches\b/.test(results.searchCapped?.header ?? "") || results.searchCapped?.cards !== 24 || results.searchCapped?.more !== 48) fail(`search did not give the full count: ${JSON.stringify(results.searchCapped)}`);
if (results.cappedPlaylistRows !== 1000 || !results.cappedPlaylistNote.includes(`first 1000 of ${results.cappedTotal} entries`)) fail(`the capped smart playlist did not say so: ${results.cappedPlaylistRows} rows, note ${JSON.stringify(results.cappedPlaylistNote)}`);
if (!(results.pagedTotal >= 550) || !new RegExp(`\\b${results.pagedTotal} items\\b`).test(results.pagedHeader ?? "") || results.pagedFirst !== `Showing 200 of ${results.pagedTotal}` || results.pagedSecond !== `Showing 400 of ${results.pagedTotal}` || results.pagedMoreLeft) fail(`the movie grid did not page: total ${results.pagedTotal}, header ${JSON.stringify(results.pagedHeader?.slice(0, 80))}, ${results.pagedFirst} → ${results.pagedSecond}, more left ${results.pagedMoreLeft}`);
if (!results.pagedCards?.every((n) => n > 0 && n < 150) || !results.pagedAtEnd?.includes(results.pagedLastTitle) || results.pagedAtEnd?.includes(results.pagedFirstTitle) || !results.pagedAtTop?.includes(results.pagedFirstTitle)) fail(`the movie grid is not windowed: cards ${JSON.stringify(results.pagedCards)}, last ${results.pagedLastTitle} at the end ${JSON.stringify(results.pagedAtEnd?.slice(-3))}, first ${results.pagedFirstTitle} at the top ${JSON.stringify(results.pagedAtTop?.slice(0, 3))}`);
if (results.pagedFocusKept !== results.pagedFocusLast || (results.pagedAfterFocus?.at(-1) === results.pagedFocusLast)) fail(`focusing the last card did not bring in the next rows: focus ${results.pagedFocusKept} / ${results.pagedFocusLast}, now last ${results.pagedAfterFocus?.at(-1)}`);
for (const [page, stops] of Object.entries(results.keyboard ?? {})) {
  const real = (stops ?? []).filter(Boolean);
  if (real.length < 5) fail(`Tab reached too little on ${page}: ${JSON.stringify(stops)}`);
  const hidden = real.filter((s) => !s.ring || !s.named).map((s) => s.el);
  if (hidden.length) fail(`Tab stops without a visible focus or a name on ${page}: ${[...new Set(hidden)].join(", ")}`);
}
if (results.axeLoaded !== true) fail(`axe-core did not load: ${results.axeLoaded}`);
for (const [page, found] of Object.entries(results.axe ?? {})) {
  if (!Array.isArray(found)) fail(`axe-core failed on ${page}: ${found}`);
  else if (found.length) fail(`accessibility problems on ${page}: ${JSON.stringify(found)}`);
}
if (/\bMovies\b|\bScan\b|\bFavourites\b/.test(results.swedishMovies ?? "")) fail(`the movies page still has English text in Swedish: ${results.swedishMovies}`);
if (!/Movies[\s\S]*Settings/.test(results.englishSidebar ?? "")) fail(`the interface did not switch back to English: ${results.englishSidebar}`);
if (!/No plugins installed/.test(results.pluginsEmpty ?? "")) fail("the plugins page did not say none are installed");
if (results.pluginOffer?.manifest?.name !== "Echo films" || results.pluginOffer?.requested?.join() !== "network:images.example.org") fail(`the plugin's manifest was not read: ${JSON.stringify(results.pluginOffer)}`);
if (!/does not ask for it/.test(results.pluginBadGrant ?? "")) fail(`a permission the plugin did not ask for was granted: ${results.pluginBadGrant}`);
if (!/not org\.kinora\.other/.test(results.pluginWrongId ?? "")) fail(`a plugin was installed under another id: ${results.pluginWrongId}`);
if (!/bad plugin id/.test(results.pluginBadRemove ?? "")) fail(`a path-like plugin id was accepted: ${results.pluginBadRemove}`);
if (results.pluginInstalled?.status !== "running" || results.pluginInstalled?.granted?.length !== 0) fail(`the plugin was not installed: ${JSON.stringify(results.pluginInstalled)}`);
if (results.pluginFiles?.join() !== "kinora-plugin.toml,plugin.wasm") fail(`the installed plugin folder is wrong: ${results.pluginFiles}`);
if (!/Echo films[\s\S]*Running[\s\S]*Send requests to images\.example\.org · not allowed/.test(results.pluginsText ?? "")) fail(`the plugin list is wrong: ${results.pluginsText}`);
if (results.pluginCandidate?.title !== "Harbour Lights Redux" || results.pluginCandidate?.subtitle !== "Echo films" || results.pluginCandidate?.year !== 2016) fail(`the plugin did not answer "Fix match": ${JSON.stringify(results.pluginCandidate)}`);
if (results.pluginApplied?.title !== "Harbour Lights Redux" || !results.pluginApplied?.genres?.includes("Drama") || !results.pluginApplied?.externalIds?.some((x) => x.provider === "plugin:org.kinora.e2e")) fail(`the plugin's match was not applied: ${JSON.stringify(results.pluginApplied && { title: results.pluginApplied.title, genres: results.pluginApplied.genres, ids: results.pluginApplied.externalIds })}`);
if (results.pluginRefreshed?.ok?.type !== "matched" || results.pluginRefreshed?.ok?.provider !== "plugin:org.kinora.e2e" || results.pluginAfterRefresh?.title !== "Harbour Lights Redux" || results.pluginAfterRefresh?.externalIds?.map((x) => x.provider).join() !== "plugin:org.kinora.e2e") fail(`refreshing a plugin match did not keep it: ${JSON.stringify(results.pluginRefreshed)} ${JSON.stringify(results.pluginAfterRefresh && { title: results.pluginAfterRefresh.title, ids: results.pluginAfterRefresh.externalIds })}`);
if (results.pluginAutoMatch?.ok?.type !== "matched" || results.pluginAutoMatch?.ok?.provider !== "plugin:org.kinora.e2e" || !results.pluginAutoDetail?.genres?.includes("Drama") || results.pluginAutoDetail?.matchStatus !== "matched") fail(`automatic matching did not ask the plugin: ${JSON.stringify(results.pluginAutoMatch)} ${JSON.stringify(results.pluginAutoDetail && { title: results.pluginAutoDetail.title, status: results.pluginAutoDetail.matchStatus, genres: results.pluginAutoDetail.genres })}`);
if (results.pluginAfterOff?.status !== "disabled" || results.pluginSearchOff !== 0) fail(`turning the plugin off did not stop it: ${JSON.stringify(results.pluginAfterOff)} ${results.pluginSearchOff}`);
if (results.pluginRemoved?.err || results.pluginFolderLeft) fail("removing the plugin left its folder");
console.log(JSON.stringify(results, (k, v) => (k === "tracks" || k === "audioDevices" ? undefined : v), 1));
