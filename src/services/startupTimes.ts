import { healthChanged, resetHealth, timeline } from "./playbackHealth";

// Memory only, opt-in. Keep only fixed categories, Cast stages and elapsed times.
// Never keep catalogue IDs, links, device names, headers or query strings.
type Category = "BitTorrent" | "HTTPS" | "Real-Debrid" | "Stremio" | "Chromecast";
const castStages = ["connect", "receiver", "video", "subtitles", "fallback", "load"] as const;
export type CastStage = typeof castStages[number];
type Sample = { category: Category; ms: number; stages?: Partial<Record<CastStage, number>> };
let generation = 0;
let active = false;
let samples: Sample[] = [];
type Failure = "streamStart" | "sourceUnavailable" | "playback" | "castStart" | "castPlayback" | "castSubtitles";
let failures: Partial<Record<Failure, number>> = {};

// Accept fixed event categories only. Error messages may contain media
// titles, device names, URLs and credentials.
export function countFailure(kind: Failure) {
  if (active) {
    failures[kind] = (failures[kind] ?? 0) + 1;
    healthChanged();
  }
}

// Do not attribute a late failure to a newly enabled measurement session.
export function trackAttempt() {
  const started = generation;
  return (kind: Failure) => { if (started === generation) countFailure(kind); };
}

export function setMeasuring(enabled: boolean) {
  generation++;
  active = enabled;
  samples = [];
  failures = {};
  history = [];
  session = undefined;
  resetHealth(enabled);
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
    healthChanged();
  };
}

// A receiver clock is a playback signal, not proof of a decoded frame.
// Only the simulated receiver can measure the latter directly.
type CastStats = {
  route: "server" | "sender";
  waits: number;
  waitMs: number;
  retries: number;
  firstProgressMs?: number;
};
let history: CastStats[] = [];
let session: { stats: CastStats; started: number; position: number; wait?: number } | undefined;

export function observeCast(
  state: Pick<import("@/types/api").PlaybackSnapshot, "castDevice" | "castServer" | "position" | "paused" | "buffering" | "idle">,
  changed = false,
) {
  if (!active) return;
  const now = performance.now();
  const route = state.castServer ? "server" : "sender";
  const playing = !!state.castDevice && !state.idle;
  const reset = !playing || changed || session?.stats.route !== route;
  if (session?.wait != null && (reset || state.paused || !state.buffering)) {
    session.stats.waitMs += Math.round(now - session.wait);
    session.wait = undefined;
    healthChanged();
  }
  if (reset) session = undefined;
  if (!playing) return;
  if (!session) {
    const stats: CastStats = { route, waits: 0, waitMs: 0, retries: 0 };
    history = [stats, ...history.slice(0, 19)];
    session = { stats, started: now, position: state.position };
    healthChanged();
  }
  if (state.paused) {
    session.position = state.position;
    session.started = now;
  } else if (state.buffering && session.wait == null) {
    session.wait = now;
    session.stats.waits++;
    healthChanged();
  } else if (!state.buffering && session.stats.firstProgressMs == null && state.position > session.position + 0.05) {
    session.stats.firstProgressMs = Math.round(now - session.started);
    healthChanged();
  }
}

export function castRetry() {
  if (active && session) { session.stats.retries++; healthChanged(); }
}

export function castHistory() {
  return history.map((stats) => ({
    ...stats, waitMs: stats.waitMs + (session?.stats === stats && session.wait != null
      ? Math.round(performance.now() - session.wait) : 0),
  }));
}

export function diagnosticSnapshot() {
  const events = timeline();
  return { startup: [...samples], cast: castHistory(), failures: { ...failures }, ...(events.length ? { timeline: events } : {}) };
}

export function timingReport() {
  return JSON.stringify(diagnosticSnapshot(), null, 2);
}
