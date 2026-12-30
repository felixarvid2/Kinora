import { backend } from "@/services/backend";
import type { ItemSummary } from "@/types/api";
import { useLoad } from "./useLoad";

type Show = Pick<ItemSummary, "id" | "unwatchedCount">;
const requests = new Map<number, Promise<ItemSummary | null>>();

// The featured episode and the show card can appear in the same frame.
// Share only an outstanding read, never cache a stale episode after playback.
export function useNextLocal(show?: Show) {
  const { data } = useLoad(async () => {
    if (!show) return null;
    const { id } = show;
    const active = requests.get(id) ?? backend.nextForShow(id).finally(() => requests.delete(id));
    requests.set(id, active);
    return { id, episode: await active };
  }, [show?.id, show?.unwatchedCount]);
  return data && data.id === show?.id ? data.episode : null;
}
