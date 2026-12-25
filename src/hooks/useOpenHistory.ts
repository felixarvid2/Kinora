import { useEffect, useRef } from "react";
import { useNavigate } from "react-router";
import { cloudFile, debridError, playCloudFile } from "@/services/debrid";
import { toast } from "@/stores/toasts";
import { backend } from "@/services/backend";
import { streamResume } from "@/services/streamResume";
import { usePlayer } from "@/stores/player";

export async function playOffline(id: number) {
  try {
    await backend.playDownload(id);
    await usePlayer.getState().refresh();
    return true;
  } catch {
    // The local copy may have been deleted outside Kinora.
    return false;
  }
}

/** Saved catalogue streams need a fresh source, ordinary files open directly. */
export function useOpenHistory({ chooseSource = false } = {}) {
  const navigate = useNavigate();
  const opening = useRef<AbortController | null>(null);
  useEffect(() => () => opening.current?.abort(), []);
  return async (location: string, title?: string | null, positionMs?: number) => {
    opening.current?.abort();
    const cloud = cloudFile(location);
    if (cloud) {
      const request = new AbortController();
      opening.current = request;
      try {
        await playCloudFile(cloud.id, cloud.fileId, title, request.signal);
        await usePlayer.getState().refresh();
        if (!request.signal.aborted) navigate("/player");
      } catch (e) {
        if (request.signal.aborted) return;
        toast.error(debridError(e));
        navigate("/streams", { state: { debrid: true } });
      }
      return;
    }
    if (!chooseSource && location.startsWith("kinora-stream://")) {
      const copies = await backend.downloads().catch(() => []);
      const copy = copies.find((d) => d.streamLocation === location && d.status === "done");
      if (copy && await playOffline(copy.id)) {
        navigate("/player");
        return;
      }
    }
    const resume = await streamResume(location, positionMs ?? 0, title);
    if (resume) {
      if (positionMs == null) {
        const point = await backend.playbackPosition(location).catch(() => null);
        resume.positionMs = point?.positionMs ?? 0;
      }
      navigate("/streams", { state: { resume } });
    } else if (await usePlayer.getState().open(location)) {
      navigate("/player");
    }
  };
}
