import { expect, it } from "vitest";
import { combineLibrary } from "./streamLibrary";

// KINORA_MEASURE_LIBRARY=1 npm test -- --reporter=default --maxWorkers=1 src/services/streamLibrary.perf.test.ts
// Keep time out of assertions. The same fixture runs on slow CI and local hardware.
const measure = process.env.KINORA_MEASURE_LIBRARY === "1";
const count = measure ? 50_000 : 1_000;
const films = Array.from({ length: count }, (_, n) => ({
  id: n + 1, title: "Film " + n, year: 1950 + n % 70, kind: "movie" as const,
}));
const links = films.filter((_, n) => n % 500 === 0).map(film => ({
  location: "kinora-stream://v1/demo/movie/" + film.id, title: film.title, year: film.year, poster: null,
}));

it.each([false, true])("shows each film once when loading successive 200-film pages (streams %s)", (mixed) => {
  const sources = mixed ? links : [];
  for (let visit = 1; visit <= 2; visit++) {
    const samples = [];
    let heap = 0;
    for (let end = 200; end <= films.length; end += 200) {
      const loaded = films.slice(0, end);
      const start = performance.now();
      const { merged, items } = combineLibrary(loaded, sources);
      samples.push(performance.now() - start);
      if (measure) heap = Math.max(heap, process.memoryUsage().heapUsed);
      expect(merged.size).toBe(mixed ? Math.ceil(end / 500) : 0);
      expect(items.length + merged.size).toBe(end);
    }
    if (measure) {
      const total = samples.reduce((sum, n) => sum + n, 0);
      samples.sort((a, b) => a - b);
      const p95 = samples[Math.ceil(samples.length * 0.95) - 1]!;
      console.log("mixed", mixed, "visit", visit, "pages", samples.length,
        "total ms", total.toFixed(2), "p95 ms", p95.toFixed(2), "peak sampled JS heap", heap);
    }
  }
}, 180_000);
