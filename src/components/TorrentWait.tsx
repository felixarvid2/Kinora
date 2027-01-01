import { useEffect, useState } from "react";
import { t } from "@/i18n";
import { backend } from "@/services/backend";

type Status = Awaited<ReturnType<typeof backend.torrentReadiness>>;

export function TorrentWait({ location }: { location: string }) {
  const [status, setStatus] = useState<Status>(null);
  useEffect(() => {
    let active = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    setStatus(null);
    async function poll() {
      const current = await backend.torrentReadiness(location).catch(() => null);
      if (!active) return;
      setStatus(current);
      if (current) timer = setTimeout(poll, 1200);
    }
    void poll();
    return () => { active = false; clearTimeout(timer); };
  }, [location]);
  if (!status) return null;
  const { ready, total, seconds } = status;
  const message = !total ? t("Checking saved torrent pieces…")
    : ready === total ? t("Torrent pieces near this scene are ready")
    : t("Pieces near this scene · {ready} of {total} ready", { ready, total }) + " · " +
      (seconds == null ? t("Waiting for data") : t("About {seconds} s left", { seconds }));
  return <p role="status" className="mb-2 rounded-lg bg-black/75 px-3 py-2 text-sm text-white">{message}</p>;
}
