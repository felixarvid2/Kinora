import { useEffect, useRef, useState } from "react";
import { LoaderCircle, Search } from "lucide-react";
import { Button } from "@/components/ui";
import { t } from "@/i18n";
import { backend } from "@/services/backend";
import { torrentRequest, type AddonStream, type SeriesVideo } from "@/services/openStreams";

// A magnet's display name often has no extension. Only contact peers after
// an explicit tap, and stop scheduling work when the user leaves this filter.
export function TorrentFormatCheck({ streams, episode, onFile }: {
  streams: AddonStream[];
  episode: SeriesVideo | null;
  onFile: (stream: AddonStream, filename: string) => void;
}) {
  const running = useRef(false);
  const [progress, setProgress] = useState<{ done: number; total: number } | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => () => { running.current = false; }, []);

  const check = async () => {
    if (running.current) return;
    running.current = true;
    setFailed(false);
    const queue = [...streams];
    let done = 0;
    setProgress({ done, total: streams.length });
    const worker = async () => {
      while (running.current) {
        const stream = queue.shift();
        if (!stream) return;
        try {
          const filename = await backend.inspectStreamTorrent(torrentRequest(stream, episode));
          if (running.current) onFile(stream, filename);
        } catch {
          if (running.current) setFailed(true);
        }
        if (running.current) setProgress({ done: ++done, total: streams.length });
      }
    };
    await Promise.all([worker(), worker()]);
    if (running.current) setProgress(null);
    running.current = false;
  };

  return (
    <div className="mb-4 space-y-2 rounded-xl border border-line bg-surface p-3 text-xs text-muted">
      <p>{t("Some torrents have no file type listed. If you check their file lists, peers can see your IP address.")}</p>
      {progress ? (
        <span role="status" className="flex items-center gap-2">
          <LoaderCircle size={14} className="animate-spin" aria-hidden />
          {t("Checking torrents ({done}/{total})", progress)}
        </span>
      ) : (
        <Button icon={Search} onClick={() => void check()}>{t("Check torrent formats")}</Button>
      )}
      {failed && !progress && <p role="status">{t("Some file lists were unavailable. Try again later.")}</p>}
    </div>
  );
}
