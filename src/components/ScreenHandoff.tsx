import { useState } from "react";
import { MonitorSmartphone } from "lucide-react";
import { Dialog } from "./Dialog";
import { Button, IconButton } from "./ui";
import { useLoad } from "@/hooks/useLoad";
import { backend } from "@/services/backend";
import { type Conflict, pauseForSync, syncNow, useSyncStatus } from "@/services/catalogueSync";
import { t } from "@/i18n";
import { toast } from "@/stores/toasts";
import { formatTime } from "@/lib/format";
import { parseStreamLocation } from "@/services/streamResume";
import { episodeCode } from "@/services/openStreams";
import type { PlaybackSnapshot } from "@/types/api";

export function ScreenHandoff({ s }: { s: PlaybackSnapshot }) {
  const enabled = useSyncStatus(state => state.enabled);
  const [busy, setBusy] = useState(false);
  const location = s.location;
  const server = /^https?:\/\/.+\/api\/items\/\d+\/stream$/.test(location ?? "");
  const stream = location && parseStreamLocation(location);
  const supported = stream && stream.provider === "org.kinora.open-streams"
    && /^(tt\d{5,12}|ia:[\w.-]{1,100})$/.test(stream.itemId);
  if (!location || (!server && (!enabled || !supported))) return null;
  const handoff = async () => {
    setBusy(true);
    try {
      if (!s.paused && !await pauseForSync(location)) throw new Error(t("Pause playback and try again."));
      if (server) {
        if (s.paused && !await backend.sendServerPosition(location)) throw new Error(t("Check your server connection."));
      } else {
        const result = await syncNow();
        if (!result) throw new Error(t("Check your server connection."));
        if (result.conflicts.length) {
          useSyncStatus.setState({ show: true });
          return;
        }
      }
      toast.success(t("Position sent. Open this title on your other device."));
    } catch (e) { toast.error((e as Error).message); }
    finally { setBusy(false); }
  };
  return <IconButton icon={MonitorSmartphone} disabled={busy || s.position < 1} label={t("Continue on another screen")} onClick={() => void handoff()} />;
}

function progress(p: Conflict["local"]) {
  return p.completed ? t("Watched") : p.positionMs ? formatTime(p.positionMs / 1000) : t("Unwatched");
}
export function SyncConflicts() {
  const { conflicts, show } = useSyncStatus();
  const [busy, setBusy] = useState(false);
  const conflict = conflicts[0];
  const location = show && conflict?.local.location;
  const { data: title } = useLoad(async () => {
    if (!location) return null;
    const activity = await backend.streamActivity();
    const root = location.replace(/\/\d+\/\d+$/, "");
    const name = activity.catalogue.find(item => item.location === root)?.title
      ?? activity.playback.find(item => item.location === location)?.title;
    return { location, name };
  }, [location]);
  if (!conflict || !show) return null;
  const parsed = parseStreamLocation(conflict.local.location);
  const id = parsed?.episode;
  const choose = async (keep_local: boolean) => {
    setBusy(true);
    try { await syncNow({ conflict, keep_local }); }
    catch (e) { toast.error((e as Error).message); }
    finally { setBusy(false); }
  };
  return <Dialog open title={t("Choose a resume point")} onClose={() => useSyncStatus.setState({ show: false })}>
    <p className="mb-2 break-all">{(title?.location === location && title?.name) || parsed?.itemId} {id && episodeCode(id.season, id.episode)}</p>
    <p className="mb-4 text-sm text-muted">{t("Both devices changed this title. Choose the progress to keep on both.")}</p>
    <div className="grid gap-3">
      <Button disabled={busy} onClick={() => void choose(true)}>{t("This device")} · {progress(conflict.local)}</Button>
      <Button disabled={busy} onClick={() => void choose(false)}>{t("Server")} · {progress(conflict.remote)}</Button>
    </div>
  </Dialog>;
}
