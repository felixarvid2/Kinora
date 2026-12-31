import { backend } from "./backend";
import { releaseDate } from "./episodeDates";
import { fetchAddonManifest, fetchAddonMeta, parseAddonMeta, storedAddonUrl } from "./openStreams";
import { libraryShow, streamedEpisodes, streamShow, type CalendarEpisode, type ShowInfo } from "./seriesCalendar";
import { loadStreamPlugin } from "./streamPlugin";
import { parseStreamTitle } from "./streamResume";
import type { ItemQuery, ItemSummary } from "@/types/api";

async function catalogueSeries(location: string, signal: AbortSignal) {
  const title = parseStreamTitle(location);
  if (!title || title.type !== "series") throw new Error("Invalid series");
  const { itemId, provider } = title;
  const plugin = await loadStreamPlugin(provider);
  signal.throwIfAborted();
  const base = storedAddonUrl();
  const manifest = plugin ? plugin.api.manifest() : await fetchAddonManifest(base, signal);
  if (!manifest || typeof manifest !== "object" || !("id" in manifest) || manifest.id !== provider)
    throw new Error("Series provider unavailable");
  signal.throwIfAborted();
  const data = plugin ? parseAddonMeta(await plugin.api.meta("series", itemId), "series")
    : await fetchAddonMeta(base, "series", itemId, signal);
  signal.throwIfAborted();
  if (data.id !== itemId || data.type !== "series") throw new Error("Unexpected series");
  const progress = await backend.streamProgress(location);
  const seen = new Set(progress.filter(p => p.watched && p.location.startsWith(location + "/"))
    .map(p => p.location.slice(location.length + 1)));
  const info = streamShow({ location, title: data.name, poster: data.poster ?? null,
    year: Number(data.releaseInfo?.match(/\b\d{4}\b/)?.[0]) || null });
  return { info, episodes: streamedEpisodes(data.videos ?? [], seen) };
}

/** A date comes from the same item query as its number and watched flag.
 * Older servers may omit dates. Do not fetch a detail page per episode. */
export async function fetchShow(show: ShowInfo, signal: AbortSignal) {
  const { source } = show;
  signal.throwIfAborted();
  if (source.kind === "stream") return catalogueSeries(source.location, signal);
  const { id, libraryId, server } = source;
  const item = server === undefined ? await backend.itemDetail(id) : await backend.remoteItem(server, id);
  if (item.kind !== "show" || item.id !== id || item.libraryId !== libraryId) throw new Error("Show unavailable");
  async function children(parentId: number, kind: "episode" | "season") {
    const rows: ItemSummary[] = [];
    const limit = 500;
    for (;;) {
      signal.throwIfAborted();
      const query: ItemQuery = { parentId, kinds: [kind], sort: "number", limit, offset: rows.length };
      const part = server === undefined ? await backend.listItems(query) : (await backend.remoteItems(server, query)).items;
      if (part.some(child => child.kind !== kind || child.parentId !== parentId || child.libraryId !== libraryId))
        throw new Error("Show changed during refresh");
      rows.push(...part);
      if (part.length < limit) return rows;
      if (rows.length >= 10000 || rows[0]?.id === part[0]?.id && rows.length > limit) throw new Error("Invalid catalogue page");
    }
  }
  const seasons = await children(id, "season");
  const episodes: CalendarEpisode[] = [];
  for (const season of seasons) {
    for (const child of await children(season.id, "episode")) {
      if (child.episodeNumber == null || child.missing) continue;
      episodes.push({ season: child.seasonNumber ?? season.seasonNumber ?? 1, episode: child.episodeNumber,
        title: child.title, released: releaseDate(child.releaseDate), itemId: child.id, watched: child.watched });
    }
  }
  return { info: libraryShow(item, server), episodes };
}
