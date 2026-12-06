// Takes the user guide's screenshots (docs/images) from the browser
// preview, whose sample library has invented titles and generated title
// cards, so no artwork from metadata sources ends up in the repository.
//
//   npm run dev &                       # Vite on :1420
//   node scripts/doc-screenshots.cjs docs/images 2
//   for f in docs/images/*.png; do ffmpeg -loglevel error -y -i "$f" -c:v libwebp -quality 88 "${f%.png}.webp" && rm "$f"; done
//
// Uses Playwright with its Chromium.
const { chromium } = require("playwright");
(async () => {
  const out = process.argv[2];
  const scale = Number(process.argv[3] ?? 1);
  const b = await chromium.launch();
  const p = await b.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: scale });
  await p.goto("http://localhost:1420/#/settings");
  await p.waitForTimeout(1000);
  const ids = await p.evaluate(async () => {
    const { backend } = await import("/src/services/backend.ts");
    const out = {};
    for (const [name, kind, path] of [["Films", "movies", "/media/Films"], ["Series", "tv", "/media/Series"], ["Music", "music", "/media/Music"]]) {
      const lib = await backend.createLibrary(name, kind);
      await backend.addLibraryFolder(lib.id, path);
      out[kind] = lib.id;
    }
    const films = await backend.listItems({ kinds: ["movie"], limit: 20, offset: 0 });
    out.film = films.find((f) => f.title === "Harbour Lights")?.id ?? films[0]?.id;
    return out;
  });
  await p.waitForTimeout(1500);
  for (const [name, route] of [["home", "#/"], ["movies", "#/movies"], ["film", `#/item/${ids.film}`]]) {
    await p.goto("http://localhost:1420/" + route);
    await p.waitForTimeout(1500);
    await p.screenshot({ path: `${out}/${name}.png` });
  }
  await b.close();
})();
