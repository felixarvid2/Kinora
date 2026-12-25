import { useNavigate } from "react-router";
import { backend } from "@/services/backend";
import { streamResume } from "@/services/streamResume";
import { usePlayer } from "@/stores/player";

/** Saved catalogue streams need a fresh source, ordinary files open directly. */
export function useOpenHistory() {
  const navigate = useNavigate();
  return async (location: string, title?: string | null, positionMs?: number) => {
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
