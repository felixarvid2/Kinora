import { useCallback } from "react";
import { useNavigate } from "react-router";
import type { ItemSummary } from "@/types/api";
import { usePlayer } from "@/stores/player";
import { isPlayable } from "@/lib/items";

/** Play an item and switch to Now Playing; containers open their detail page instead. */
export function usePlayItem() {
  const navigate = useNavigate();
  return useCallback(
    async (item: Pick<ItemSummary, "id" | "kind">, resume = true) => {
      if (!isPlayable(item.kind)) {
        navigate(`/item/${item.id}`);
        return;
      }
      if (await usePlayer.getState().playItem(item.id, resume)) navigate("/player");
    },
    [navigate],
  );
}
