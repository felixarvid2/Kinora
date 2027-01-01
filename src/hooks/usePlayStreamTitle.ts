import { playTimestamp } from "@/services/playbackHealth";
import { useEffect, useRef, useState } from "react";
import { useNavigate } from "react-router";
import { backend } from "@/services/backend";
import { episodeKey, quickPlay, type LibraryStream } from "@/services/streamLibrary";
import { playDownloaded } from "@/stores/player";
import { toast } from "@/stores/toasts";

/** One explicit request, shared by Home, the profile queue and the library.
 * A late download lookup must never start playback after leaving a card. */
export function usePlayStreamTitle(item?: LibraryStream) {
  const navigate = useNavigate();
  const key = item && episodeKey(item);
  const pending = useRef<AbortController | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    setBusy(false);
    return () => pending.current?.abort();
  }, [key, item?.location]);

  const play = async () => {
    if (!item) return;
    const clickedAt = playTimestamp();
    pending.current?.abort();
    const request = new AbortController();
    pending.current = request;
    setBusy(true);
    try {
      if (key) {
        const copies = await backend.downloads().catch(() => []);
        if (request.signal.aborted) return;
        const copy = copies.find(d => d.streamLocation === key && d.status === "done");
        if (copy) {
          await playDownloaded(copy.id, key);
          if (!request.signal.aborted) navigate("/player");
          return;
        }
      }
      navigate("/streams", { state: { streamTitle: quickPlay(item, clickedAt) } });
    } catch (e) {
      if (!request.signal.aborted) toast.error((e as Error).message);
    } finally {
      if (pending.current === request) {
        pending.current = null;
        setBusy(false);
      }
    }
  };
  return { busy, play };
}
