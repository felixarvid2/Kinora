import { useEffect, useState } from "react";
import { backend } from "@/services/backend";
import type { HomeSection } from "@/services/homeLayout";
import { mediaCards, type HomeCard } from "@/services/homeContent";
import type { ItemSummary, RemoteServer } from "@/types/api";

type Shelf = "continue" | "next" | "recent" | "favorites";
type Result = { server: RemoteServer; shelf: Shelf; cards: HomeCard[] };

/** A slow or unreachable server must not hold up local rows, other
 * servers or even another row from the same server. */
export function useHomeServers(visible: Set<HomeSection>, online: boolean, revision: number, location?: string | null) {
  const [results, setResults] = useState<Result[]>([]);
  const [unavailable, setUnavailable] = useState(false);
  const [retry, setRetry] = useState(0);
  useEffect(() => {
    let live = true;
    setResults(old => old.length ? [] : old);
    setUnavailable(false);
    if (!online) return;
    const resume = visible.has("continue_watching");
    const next = visible.has("next_up");
    const recent = visible.has("recently_added_movies") || visible.has("recently_added_shows");
    const favorites = visible.has("favorites") || visible.has("my_list");
    if (!(resume || next || recent || favorites)) return;
    const failed = () => { if (live) setUnavailable(true); };
    void backend.remoteServers().then(servers => {
      if (!live) return;
      for (const server of servers) {
        const load = (shelf: Shelf, request: Promise<ItemSummary[]>) => {
          void request.then(items => {
            if (!live || !items.length) return;
            const cards = mediaCards(items, server);
            setResults(old => [...old, { server, shelf, cards }].sort((a, b) => a.server.id - b.server.id));
          }).catch(failed);
        };
        if (resume) load("continue", backend.remoteResumeRow(server.id, false));
        if (next) load("next", backend.remoteResumeRow(server.id, true));
        if (recent) load("recent", backend.remoteItems(server.id, {
          kinds: ["movie", "show"], sort: "added", descending: true, limit: 32,
        }).then(page => page.items));
        if (favorites) load("favorites", backend.remoteItems(server.id, {
          favoritesOnly: true, sort: "title", limit: 24,
        }).then(page => page.items));
      }
    }).catch(failed);
    return () => { live = false; };
  }, [visible, online, revision, location, retry]);
  const cards = (shelf: Shelf) => online ? results.flatMap(r => r.shelf === shelf ? r.cards : []) : [];
  return { cards, unavailable: online && unavailable, reload: () => setRetry(n => n + 1) };
}
