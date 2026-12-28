// Memory only, opt-in. Keep only fixed categories, Cast stages and elapsed times.
// Never keep catalogue IDs, links, device names, headers or query strings.
type Category = "BitTorrent" | "HTTPS" | "Real-Debrid" | "Stremio" | "Chromecast";
const castStages = ["connect", "receiver", "video", "subtitles", "fallback", "load"] as const;
export type CastStage = typeof castStages[number];
type Sample = { category: Category; ms: number; stages?: Partial<Record<CastStage, number>> };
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

export function measureStartup(category: Category): (progress?: string) => void {
  if (!active) return () => {};
  const run = generation;
  const start = performance.now();
  let finished = false;
  let previous = 0;
  let stage: CastStage = "connect";
  const stages: Partial<Record<CastStage, number>> = {};
  return (progress) => {
    if (!active || generation !== run || finished) return;
    const ms = Math.round(performance.now() - start);
    // Native work may overlap. Count time in the visible phase exactly once,
    // accumulating repeated steps when the TV needs a compatibility retry.
    if (category === "Chromecast") {
      const next = castStages.find((value) => value === progress);
      if (progress !== undefined && !next) return;
      if (ms > previous) stages[stage] = (stages[stage] ?? 0) + ms - previous;
      previous = ms;
      if (next) stage = next;
    }
    if (progress !== undefined) return;
    finished = true;
    const sample: Sample = { category, ms };
    if (Object.keys(stages).length) sample.stages = stages;
    samples = [sample, ...samples.slice(0, 19)];
  };
}
