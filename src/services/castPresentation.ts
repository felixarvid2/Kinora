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
  const fallback = { jumps: castJumps(s, null) };
  // Some devices do not support Web Crypto. Never hold up the media
  // session for optional artwork or a slow intro lookup.
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    const card = streamCard(location);
    const markers = online ? requestMarkers(location, true) : null;
    const result = await Promise.race([
      Promise.all([card, markers]).then(([saved, ranges]) => {
        const artwork = online ? saved?.images.find(src => safeImage(src, settings.interface.hide_spoilers))
          ?? archiveArtwork(location) : undefined;
        return { artwork, jumps: castJumps(s, ranges) };
      }),
      new Promise<CastPresentation>(resolve => { timer = setTimeout(() => resolve(fallback), 450); }),
    ]);
    return { presentation: result };
  } finally { clearTimeout(timer); }
}
