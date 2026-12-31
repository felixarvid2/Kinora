import type { AppSettings, PlaybackSnapshot, StreamSegments } from "@/types/api";
import { archiveArtwork, streamCard } from "./resumeArtwork";
import { requestMarkers } from "./autoIntro";
import { skipTarget } from "./segments";

export type CastJump = { kind: "intro" | "credits"; start: number; end: number };
export type CastPresentation = { artwork?: string; jumps: CastJump[] };

// Respect chapter precedence and never turn a guessed 90-second jump
// into an automatic button on someone else's screen.
export function castJumps(s: Pick<PlaybackSnapshot, "duration" | "chapters">, markers: StreamSegments | null) {
  const starts = s.chapters.slice(0, 512).map(c => c.time);
  if (markers?.intro) starts.push(markers.intro.start_ms / 1000);
  if (markers?.outro) starts.push(markers.outro.start_ms / 1000);
  const jumps: CastJump[] = [];
  for (const start of starts) {
    const target = skipTarget({ ...s, position: start }, markers, false);
    if (!target || target.estimate || jumps.some(j => j.kind === target.kind)) continue;
    jumps.push({ kind: target.kind, start, end: target.seconds });
  }
  return jumps;
}

function safeImage(src: string, hide: boolean) {
  // Native code validates the allow-list again before any handoff.
  if (!/^https:\/\/(?:images\.metahub\.space\/(?:poster|background|episode)\/|image\.tmdb\.org\/t\/p\/|archive\.org\/services\/img\/)[\w./-]+$/.test(src)) return false;
  return !hide || /\/(?:poster|background)\//.test(src);
}

export async function presentation(s: PlaybackSnapshot, settings: AppSettings) {
  const location = s.location;
  const online = settings.metadata.online_lookup;
  if (!location) return {};
  if (!online) return { presentation: { jumps: castJumps(s, null) } };
  // Give both optional lookups the same budget, but keep the one that
  // finished in time. Marker lookup can still populate the player cache.
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    const deadline = new Promise<null>(resolve => { timer = setTimeout(() => resolve(null), 450); });
    const [saved, ranges] = await Promise.all([
      Promise.race([streamCard(location), deadline]),
      Promise.race([requestMarkers(location, true), deadline]),
    ]);
    const hide = settings.interface.hide_spoilers;
    const artwork = saved?.images.find(src => safeImage(src, hide))
      ?? (hide ? undefined : archiveArtwork(location));
    return { presentation: { artwork, jumps: castJumps(s, ranges) } };
  } finally { clearTimeout(timer); }
}
