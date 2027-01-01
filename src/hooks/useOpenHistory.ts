import { playTimestamp } from "@/services/playbackHealth";
import { useEffect, useRef } from "react";
import { useNavigate } from "react-router";
import { cloudFile, debridError, playCloudFile } from "@/services/debrid";
import { toast } from "@/stores/toasts";
import { backend } from "@/services/backend";
import { playPreferences } from "@/services/playPreferences";
import { quickPlay } from "@/services/streamLibrary";
import { type CloudFailure, parseStreamLocation, streamResume } from "@/services/streamResume";
import { replaySelection, UnavailableCloudSource, UnavailableSource } from "@/services/savedStreams";
import { isActive, playCatalogueStream, playDownloaded, usePlayer } from "@/stores/player";
import { isAndroid } from "@/lib/device";
import { t } from "@/i18n";

export async function playOffline(id: number, location: string) {
  try {
    await playDownloaded(id, location);
    return true;
  } catch {
    // The local copy may have been deleted outside Kinora.
    return false;
  }
}

export function useOpenHistory({ chooseSource = false } = {}) {
  const navigate = useNavigate();
  const opening = useRef<AbortController | null>(null);
  useEffect(() => () => opening.current?.abort(), []);
  return async (location: string, title?: string | null, positionMs?: number, choose = chooseSource) => {
    const clickedAt = playTimestamp();
    opening.current?.abort();
    const request = new AbortController();
    opening.current = request;
    const { signal } = request;
    const { snapshot, send } = usePlayer.getState();
    const playing = isActive(snapshot) && snapshot.location === location;
    const cloud = cloudFile(location);
    if (!cloud && !choose && playing && !snapshot.buffering) {
      if (snapshot.paused) await send({ type: "play" });
      if (!signal.aborted) navigate("/player");
      return;
    }
    const showPlayer = () => {
      const current = usePlayer.getState().snapshot;
      // AppLayout already navigates for newly started Android videos.
      if (signal.aborted || (isAndroid() && !playing && isActive(current) && current.hasVideo && current.location === location)) return;
      navigate("/player");
    };
    if (cloud) {
      try {
        await playCloudFile(cloud.id, cloud.fileId, title, signal);
        await usePlayer.getState().refresh();
        showPlayer();
      } catch (e) {
        if (signal.aborted) return;
        toast.error(debridError(e));
        navigate("/settings/streams", { state: { debrid: true } });
      }
      return;
    }
    let cloudFailure: CloudFailure | undefined;
    let failedReplay = false;
    let checkLimits = false;
    if (!choose && parseStreamLocation(location)) {
      // Resolve local history while checking for a completed download.
      // Only start a stream if the offline copy cannot play.
      const [downloads, history] = await Promise.allSettled([backend.downloads(), backend.streamReplay(location)]);
      const copies = downloads.status === "fulfilled" ? downloads.value : [];
      if (signal.aborted) return;
      const copy = copies.find((d) => d.streamLocation === location && d.status === "done");
      if (copy && await playOffline(copy.id, location)) {
        showPlayer();
        return;
      }
      try {
        if (history.status === "rejected") throw history.reason;
        const selection = await replaySelection(location, history.value, title);
        if (signal.aborted) return;
        const prefs = playPreferences();
        // History identifies a file but carries no reliable size. Resolve
        // the latest listing before applying an explicit hard limit.
        checkLimits = !!selection && (prefs.maxGiB !== "any"
          || (prefs.delivery === "cloudOnly" && !selection.viaDebrid && !selection.stremio?.cached));
        if (selection && !checkLimits) {
          // Probe stored web links before the player adopts the queue entry.
          // A torrent the user explicitly chose to resume stays a torrent.
          selection.automatic = !!history.value && history.value.kind !== "torrent";
          selection.clickedAt = clickedAt;
          if (await playCatalogueStream(selection, signal)) showPlayer();
          return;
        }
      } catch (e) {
        if (signal.aborted) return;
        if (e instanceof UnavailableSource) {
          if (e instanceof UnavailableCloudSource) cloudFailure = e.failure;
          failedReplay = history.status === "fulfilled" && !!history.value;
        } else toast.info(e instanceof Error && e.message ? e.message : t("The saved source could not be opened. Choose another source."));
      }
    }
    if (signal.aborted) return;
    const resume = await streamResume(location, positionMs ?? 0, title);
    if (signal.aborted) return;
    if (resume) {
      if (cloudFailure) resume.cloudFailure = cloudFailure;
      if (failedReplay) resume.failedReplay = true;
      if (positionMs == null) {
        const point = await backend.playbackPosition(location).catch(() => null);
        resume.positionMs = point?.positionMs ?? 0;
      }
      if (signal.aborted) return;
      // Only an explicit Resume on a known title can initiate a new lookup.
      const retry = !choose && resume.provider && resume.itemId && (checkLimits || (failedReplay && playPreferences().retry));
      const streamTitle = retry ? quickPlay({
        location: resume.episode ? location.replace(/\/\d+\/\d+$/, "") : location,
        title: resume.title, episode: resume.episode, poster: null, year: null,
      }, clickedAt) : undefined;
      navigate("/streams", { state: { resume, streamTitle } });
    } else if (await usePlayer.getState().open(location)) {
      showPlayer();
    }
  };
}
