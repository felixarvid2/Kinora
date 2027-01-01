// One in-memory attempt. Never store media identifiers, error text, receiver
// names or URLs. The native exporter validates these codes independently.
export type Problem = "sourceSlow" | "networkError" | "sourceUnavailable" | "bufferEmpty" | "buffering"
  | "waitingForTv" | "encoderBusy" | "encoderUnavailable" | "conversionFailed"
  | "receiverLost" | "accessDenied" | "failed";
export type Milestone = Problem | "play" | "sourceSelected" | "open" | "loaded"
  | "firstFrame" | "cast" | "server" | "connect" | "receiver" | "preparing"
  | "remuxed" | "encoded" | "load" | "accepted" | "progress" | "paused"
  | "playing" | "reconnecting" | "stopped";
export type Point = { event: Milestone; ms: number };
type State = {
  paused: boolean;
  buffering: boolean;
  cacheSeconds: number | null;
  castDevice?: string;
  encoder?: import("@/types/api").TvSession["encoder"];
};
type Attempt = {
  start: number;
  cast: boolean;
  points: Point[];
  initialPosition?: number;
  progressed?: boolean;
  state?: Milestone;
  ended?: boolean;
};

let enabled = false;
let attemptId = 0;

export function playTimestamp() {
  return enabled ? performance.now() : undefined;
}
let current: Attempt | undefined;
const listeners = new Set<() => void>();
let revision = 0;
export const healthRevision = () => revision;
export function subscribeHealth(listener: () => void) {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}
export function healthChanged() {
  revision++;
  for (const listener of listeners) listener();
}

export function resetHealth(on: boolean) {
  enabled = on;
  current = undefined;
  healthChanged();
}

export function timeline(): Point[] {
  return current?.points.map(p => ({ ...p })) ?? [];
}

export function waitingReason(s: State): Problem | undefined {
  if (s.paused || !s.buffering) return;
  if (s.encoder?.busy) return "encoderBusy";
  if (s.encoder?.failed) return "conversionFailed";
  if (s.cacheSeconds != null && s.cacheSeconds < 1) return "bufferEmpty";
  if (s.castDevice && (s.cacheSeconds ?? 0) >= 4) return "waitingForTv";
  return "buffering";
}

// Only explicit evidence should be presented as a cause. A clock stall
// alone is not evidence that the video encoder or network has failed.
export function classifyFailure(error: unknown): Problem {
  if (error instanceof Error && error.cause instanceof Error && error.cause !== error) {
    return classifyFailure(error.cause.message);
  }
  const message = error instanceof Error ? error.message : typeof error === "string" ? error : "";
  if (/encoder busy|no free encoder|encoder is busy/i.test(message)) return "encoderBusy";
  if (/encoding unavailable|requires a working H.264 encoder/i.test(message)) return "encoderUnavailable";
  if (/conversion failed|timed out converting|encoder produced no video/i.test(message)) return "conversionFailed";
  if (/Cannot connect to Chromecast|Chromecast (?:connection|handshake|write|seek) timed out|stopped responding|no media request reached|did not confirm TV|could not start the media receiver/i.test(message)) return "receiverLost";
  if (/^(rd_access|rd_auth|addon_auth)$/.test(message)) return "accessDenied";
  if (/^(rd_network|addon_network)$/.test(message)) return "networkError";
  if (/^(rd_expired|rd_missing|rd_file|rd_episode|rd_content|rd_range|addon_source)$/.test(message)) return "sourceUnavailable";
  if (/source timed out|timed out (?:waiting for|checking).*(torrent|source|pieces|metadata)/i.test(message)) return "sourceSlow";
  return "failed";
}

function mark(event: Milestone) {
  const a = current;
  if (!a || a.ended || a.points.at(-1)?.event === event) return;
  const ms = Math.max(a.points.at(-1)?.ms ?? 0, Math.round(performance.now() - a.start));
  // Retain startup events and the most recent state changes.
  if (a.points.length === 32) a.points.splice(12, 1);
  a.points.push({ event, ms });
  healthChanged();
}

export function beginHealth(kind: "cast" | "local" | "stream", clickedAt?: number) {
  if (!enabled) return;
  const now = performance.now();
  const start = clickedAt != null && Number.isFinite(clickedAt) && clickedAt >= 0 && clickedAt <= now ? clickedAt : now;
  const cast = kind === "cast";
  const attempt: Attempt = { start, cast, points: [{ event: cast ? "cast" : "play", ms: 0 }] };
  attemptId++;
  current = attempt;
  if (kind === "stream") mark("sourceSelected");
  mark(cast ? "connect" : "open");
  return {
    fail(error: unknown) {
      if (current === attempt) endHealth(error === "Casting cancelled" ? "stopped" : classifyFailure(error));
    },
    cancel() { if (current === attempt) endHealth("stopped"); },
  };
}

export function endHealth(reason: Problem | "stopped") {
  if (!current || current.ended) return;
  mark(reason);
  current.ended = true;
}

export function localMilestone(event: "loaded" | "firstFrame") {
  if (!current || current.cast || current.ended || current.points.some(p => p.event === event)) return;
  mark(event);
}

export function castMilestone(phase: string) {
  if (!current?.cast) return;
  switch (phase) {
    case "connect": case "receiver": case "server": case "load": case "accepted": mark(phase); break;
    case "prepare-start": mark("preparing"); break;
    case "remux-ready": mark("remuxed"); break;
    case "encode-ready": mark("encoded"); break;
    case "fallback": case "reconnecting": mark("reconnecting"); break;
  }
}

// Bind polls to the originating attempt without keeping a server/session ID
// in the diagnostic data. A later Play or opt-out invalidates the binding.
export function serverAttempt() {
  const id = attemptId;
  return () => !!current?.cast && attemptId === id;
}

export function observeHealth(s: State & { position: number; idle: boolean; checkingResume?: boolean }) {
  const a = current;
  if (!a || a.ended || s.idle || s.checkingResume || a.cast !== !!s.castDevice) return;
  if (a.cast && !a.progressed) {
    if (s.paused || a.initialPosition == null) a.initialPosition = s.position;
    else if (!s.buffering && s.position > a.initialPosition + 0.05) {
      a.progressed = true;
      mark("progress");
    }
  }
  if (!a.cast && !a.state && !a.points.some(p => p.event === "loaded")) return;
  const state = s.paused ? "paused" : waitingReason(s) ?? "playing";
  if (state !== a.state) {
    // Don't report a normal initial state as evidence of a frame.
    if (a.state || state !== "playing") mark(state);
    a.state = state;
  }
}
