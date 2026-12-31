/** A provider may give a local date, or an instant with a time zone. Never
 * parse a date-only value as midnight UTC and move it to the previous day. */
export function localDay(date = new Date()): string {
  return [String(date.getFullYear()).padStart(4, "0"), String(date.getMonth() + 1).padStart(2, "0"),
    String(date.getDate()).padStart(2, "0")].join("-");
}

export function releaseDate(raw: unknown): string | undefined {
  if (typeof raw !== "string" || !/^\d{4}-\d\d-\d\d(?:T\d\d:\d\d(?::\d\d(?:\.\d{1,9})?)?(?:Z|[+-]\d\d:\d\d))?$/.test(raw)) return;
  const day = raw.slice(0, 10);
  const date = new Date(day + "T12:00Z");
  if (!Number.isFinite(date.getTime()) || date.toISOString().slice(0, 10) !== day || !Number.isFinite(Date.parse(raw))) return;
  return raw;
}

export function airDay(value?: string) {
  return value && value.length > 10 ? localDay(new Date(value)) : value;
}

export function upcoming(episode: { released?: string }, now = new Date()) {
  const { released } = episode;
  if (!released) return false;
  return released.length === 10 ? released > localDay(now) : Date.parse(released) > now.getTime();
}

export function episodeNumberKey(episode: { season: number; episode: number }) {
  return episode.season + "/" + episode.episode;
}
