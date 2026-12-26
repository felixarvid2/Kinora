// Memory only, opt-in. The category and elapsed time are the full record.
// Never keep catalogue IDs, links, device names, headers or query strings.
type Category = "BitTorrent" | "HTTPS" | "Real-Debrid" | "Stremio" | "Chromecast";
type Sample = { category: Category; ms: number };
let generation = 0;
let active = false;
let samples: Sample[] = [];

export function setMeasuring(enabled: boolean) {
  generation++;
  active = enabled;
  samples = [];
}

export function startupTimes() {
  return { active, samples: [...samples] };
}

export function measureStartup(category: Category) {
  if (!active) return () => {};
  const run = generation;
  const start = performance.now();
  return () => {
    if (active && generation === run) {
      samples = [{ category, ms: Math.round(performance.now() - start) }, ...samples.slice(0, 19)];
    }
  };
}
