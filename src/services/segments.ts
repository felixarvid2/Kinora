import type { PlaybackSnapshot, StreamSegments } from "@/types/api";

const intro = /^(intro|opening( credits| theme| sequence)?|op|vinjett|förtexter)(\s*[-:–].*)?$/i;
const credits = /^(credits|end credits|closing credits|outro|ending|ed|eftertexter|sluttexter)(\s*[-:–].*)?$/i;

type Target = { kind: "intro" | "credits"; seconds: number; estimate?: boolean };

/** Chapter timestamps belong to this particular cut. Always use the actual
 * playhead here, since mpv's current chapter can lag behind the Cast receiver. */
export function skipTarget(
  { position, duration, chapters }: Pick<PlaybackSnapshot, "position" | "duration" | "chapters">,
  markers: StreamSegments | null,
  episode: boolean,
): Target | null {
  if (!duration || duration < 30 || position < 0) return null;
  const post = (markers?.post_credits?.start_ms ?? 0) / 1000;
  if (post > 0 && position >= post) return null;
  // Leave the last seconds to play so the normal EOF handler can run.
  const limit = Math.min(duration - 2, post > 0 ? post : duration);
  const target = (kind: Target["kind"], time: number, estimate = false): Target | null => {
    const seconds = Math.min(time, limit);
    return seconds > position + 1 ? { kind, seconds, estimate } : null;
  };

  let hasIntro = false;
  let hasCredits = false;
  for (const [i, chapter] of chapters.entries()) {
    const title = chapter.title?.trim() ?? "";
    const next = chapters[i + 1]?.time ?? duration;
    const opening = intro.test(title) && chapter.time < duration / 2 && next - chapter.time <= 300;
    const closing = credits.test(title) && chapter.time >= duration / 2;
    hasIntro ||= opening;
    hasCredits ||= closing;
    if (chapter.time <= position && position < next) {
      if (opening) return target("intro", next);
      if (closing) return target("credits", next);
    }
  }
  for (const kind of ["intro", "credits"] as const) {
    const range = kind === "intro" ? markers?.intro : markers?.outro;
    if (!range) continue;
    const start = range.start_ms / 1000;
    const end = range.end_ms / 1000;
    if (start < 0 || end <= start || end > duration + 5) continue;
    if (kind === "intro" ? end - start > 300 || start >= duration / 2 : start < duration / 2) continue;
    if (start <= position && position < end) return target(kind, end);
  }

  // With no markers, only offer explicit manual jumps with a visible distance.
  if (duration < 600) return null;
  if (episode && !hasIntro && !markers?.intro && !markers?.no_intro && position < 90) {
    return target("intro", position + 90, true);
  }
  if (!hasCredits && !markers?.outro && !markers?.no_outro && duration - position < Math.min(180, duration * 0.05)) {
    return target("credits", limit, true);
  }
  return null;
}
