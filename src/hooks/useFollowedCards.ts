import { useEffect, useMemo, useState } from "react";
import { backend } from "@/services/backend";
import { useFollows } from "@/services/followedShows";
import { cardId, combineCards, mediaCards, type HomeCard } from "@/services/homeContent";
import { remaining, type FollowedShow } from "@/services/seriesCalendar";
import { episodeKey } from "@/services/streamLibrary";
import type { RemoteServer } from "@/types/api";

/** Order by latest arrival but always offer the first unwatched episode.
 * A new season must not take someone past the previous finale. */
export function picks(shows: FollowedShow[]) {
  const sources = new Map<number | undefined, number[]>();
  const streams: HomeCard[] = [];
  const ranks = new Map<string, number>();
  for (const show of shows) {
    const { source, title, year, poster } = show;
    const available = remaining(show);
    const first = available[0];
    if (!first) continue;
    const rank = available.reduce((last, ep) => Math.max(last, ep.availableAt ?? 0), 0);
    if (source.kind === "stream") {
      const stream = { location: source.location, title, year, poster, episode: { season: first.season, episode: first.episode } };
      streams.push({ kind: "stream", stream });
      ranks.set(episodeKey(stream)!, rank);
    } else if (first.itemId != null) {
      const ids = sources.get(source.server) ?? [];
      ids.push(first.itemId);
      sources.set(source.server, ids);
      ranks.set((source.server == null ? "local" : "remote/" + source.server) + "/" + first.itemId, rank);
    }
  }
  return { sources, streams, ranks };
}

export function useFollowedCards(visible: boolean, online: boolean) {
  const shows = useFollows(s => s.shows);
  const { sources, streams, ranks } = useMemo(() => picks(visible ? shows : []), [shows, visible]);
  const [results, setResults] = useState<HomeCard[]>([]);
  useEffect(() => {
    let live = true;
    setResults(old => old.length ? [] : old);
    // Bulk read per library source. A slow server does not block the rest.
    const load = async (ids: number[], server?: RemoteServer) => {
      const query = { ids, limit: ids.length, kinds: ["episode" as const] };
      const rows = server ? (await backend.remoteItems(server.id, query)).items : await backend.listItems(query);
      if (!live) return;
      const cards = mediaCards(rows.filter(item => ids.includes(item.id) && !item.missing && !item.watched), server);
      setResults(old => [...old, ...cards]);
    };
    const local = sources.get(undefined);
    if (local) void load(local).catch(() => undefined);
    if (online && sources.size > Number(!!local)) void backend.remoteServers().then(servers => {
      if (!live) return;
      for (const server of servers) {
        const ids = sources.get(server.id);
        if (ids) void load(ids, server).catch(() => undefined);
      }
    }).catch(() => undefined);
    return () => { live = false; };
  }, [sources, online]);
  const rank = (card: HomeCard) => ranks.get(cardId(card)) ?? 0;
  const items = results.filter(c => ranks.has(cardId(c)) && c.kind === "media" && (online || !c.server));
  return combineCards(items.filter(c => c.kind === "media" && !c.server), items, streams)
    .sort((a, b) => rank(b) - rank(a)).slice(0, 24);
}
