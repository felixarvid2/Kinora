// Offline copies of streams and Kinora server items: progress, pause and resume,
// play, remove.

import { useEffect, useState } from "react";
import { isAndroid } from "@/lib/device";
import { Link, useNavigate } from "react-router";
import { Download as DownloadIcon, Pause, Play, RotateCcw, Trash2 } from "lucide-react";
import { Button, EmptyState, ErrorState, IconButton, PageHeader, Toggle } from "@/components/ui";
import { TravelPanel } from "@/components/TravelPanel";
import { Artwork } from "@/components/Media";
import { backend } from "@/services/backend";
import { useDownloads } from "@/hooks/useDownloads";
import { cleanupEnabled, removeCopy, setCleanup, offlineTracks } from "@/services/offlineEpisodes";
import { languageName } from "@/lib/format";
import { useLoad } from "@/hooks/useLoad";
import { playDownloaded } from "@/stores/player";
import { toast } from "@/stores/toasts";
import { formatBytes } from "@/lib/items";
import { t } from "@/i18n";
import type { Download, ItemSummary, RemoteServer } from "@/types/api";

/** Share of the file received, 0..1, when the size is known. */
export function progressOfDownload(d: Pick<Download, "receivedBytes" | "sizeBytes" | "status"> & Partial<Pick<Download, "maxHeight" | "progress">>): number | null {
  if (d.status === "done") return 1;
  if (d.maxHeight != null) return d.progress ?? 0;
  if (!d.sizeBytes) return null;
  return Math.min(1, d.receivedBytes / d.sizeBytes);
}

export function describeDownload(d: Download, wifiOnly = false): string {
  const received =
    d.sizeBytes && d.maxHeight == null
      ? t("{received} of {size}", { received: formatBytes(d.receivedBytes), size: formatBytes(d.sizeBytes) })
      : formatBytes(d.receivedBytes);
  const quality = d.maxHeight != null ? `${d.maxHeight}p · ` : "";
  switch (d.status) {
    case "done":
      return `${quality}${d.sizeBytes ? formatBytes(d.sizeBytes) : t("Downloaded")}`;
    case "queued": return wifiOnly ? t("Waiting for Wi-Fi") : t("Queued");
    case "downloading":
      return d.maxHeight != null
        ? `${quality}${t("The server is converting it")} · ${Math.round((d.progress ?? 0) * 100)} %`
        : `${t("Downloading")} · ${received}`;
    case "paused":
      return d.maxHeight != null ? `${quality}${t("Paused")} · ${t("starts over when resumed")}` : `${t("Paused")} · ${received}`;
    case "failed":
      return d.error === "travel storage limit" ? t("Storage limit reached or file size unknown") : `${t("Failed")} · ${d.error ?? t("unknown error")}`;
  }
}

/** Enough of an item for the artwork component. */
function asItem(d: Download): ItemSummary {
  return { id: d.itemId, title: d.title, kind: d.kind, poster: d.poster, parentTitle: null } as ItemSummary;
}

export function DownloadsPage() {
  const { data: downloads, error, reload: load } = useDownloads();
  const [cleanup, setClean] = useState(cleanupEnabled);
  const { data: space } = useLoad(backend.downloadSpace, [downloads]);
  const [wifi, setWifi] = useState<boolean | null>(null);
  useEffect(() => { if (isAndroid()) void backend.wifiDownloads().then(setWifi).catch(() => {}); }, []);
  const [offlineOnly, setOfflineOnly] = useState(false);
  const completed = downloads?.filter((d) => d.status === "done") ?? [];
  const stored = downloads?.reduce((bytes, d) =>
    bytes + (d.status === "done" ? d.sizeBytes ?? d.receivedBytes : d.receivedBytes), 0);
  const [servers, setServers] = useState<RemoteServer[]>([]);
  const navigate = useNavigate();

  useEffect(() => {
    void backend.remoteServers().then(setServers).catch(() => undefined);
  }, []);

  const act = async (f: () => Promise<unknown>) => {
    try {
      await f();
    } catch (e) {
      toast.error((e as Error).message);
    }
    void load();
  };

  const play = async (d: Download) => {
    try {
      await playDownloaded(d.id, d.streamLocation);
      navigate("/player");
    } catch (e) {
      toast.error((e as Error).message);
    }
  };

  const serverName = (id: number) => servers.find((s) => s.id === id)?.name ?? t("Kinora server");

  return (
    <>
      <PageHeader title={t("Downloads")} subtitle={t("Offline copies from Streams and Kinora servers.")} />
      <TravelPanel copies={downloads ?? []} reload={load} />
      {space != null && <p className="mb-3 text-sm text-muted" role="status">{t("{size} free", { size: formatBytes(space) })}</p>}
      <div className="mb-4"><Toggle label={t("Remove finished travel episodes")} checked={cleanup}
        description={t("Remove automatic copies after offline playback ends. Keep manual downloads and history.")}
        onChange={(v) => { setCleanup(v); setClean(v); }} /></div>
      {wifi !== null && <div className="mb-5">
        <Toggle label={t("Download on Wi-Fi only")} checked={wifi}
          description={t("Pause transfers when Wi-Fi disconnects and resume when it returns while Kinora is open.")}
          onChange={v => void act(async () => setWifi(await backend.wifiDownloads(v)))} />
      </div>}
      {!!downloads?.length && (
        <div className="mb-4 flex flex-wrap items-center justify-between gap-3">
          <span className="text-sm text-muted" role="status">
            {t("{ready} of {total} ready offline · {size} stored", {
              ready: completed.length, total: downloads.length, size: formatBytes(stored ?? 0),
            })}
          </span>
          <Button aria-pressed={offlineOnly} variant={offlineOnly ? "primary" : "secondary"}
            onClick={() => setOfflineOnly(!offlineOnly)}>{t("Available offline")}</Button>
        </div>
      )}
      {offlineOnly && !!downloads?.length && !completed.length && (
        <p className="text-sm text-muted">{t("No downloads are ready yet.")}</p>
      )}
      {error && <ErrorState error={error} onRetry={load} />}
      {downloads && downloads.length === 0 ? (
        <EmptyState
          icon={DownloadIcon}
          title={t("No downloads yet")}
          action={
            <div className="flex flex-wrap justify-center gap-2">
              <Link to="/streams"><Button variant="primary">{t("Streams")}</Button></Link>
              <Link to="/network"><Button>{t("Open a Kinora server")}</Button></Link>
            </div>
          }
        >
          {t(
            "Choose Download next to a source in Streams or on a Kinora server to watch a film or episode offline.",
          )}
        </EmptyState>
      ) : (
        downloads && <ul className="space-y-3" aria-label={t("Downloads")}>
          {(offlineOnly ? completed : downloads).map((d) => {
            const progress = progressOfDownload(d);
            const tracks = d.streamLocation && offlineTracks(d.id, d.streamLocation);
            const details = tracks && [tracks.audio && t("Audio") + " · " + languageName(tracks.audio.language),
              tracks.subtitle !== undefined && t("Subtitles") + " · " + (tracks.subtitle ? languageName(tracks.subtitle.language) : t("Off"))].filter(Boolean).join(" / ");
            return (
              <li key={d.id} className="flex items-center gap-4 rounded-2xl border border-line bg-surface p-3 pr-4">
                <Artwork item={asItem(d)} className="w-14 shrink-0" />
                <div className="min-w-0 flex-1">
                  <div className="truncate text-sm font-semibold">{d.travel && t("Travel mode") + " · "}{d.title}</div>
                  <div className="truncate text-xs text-muted">{[d.subtitle, d.streamLocation ? (d.streamKind === "torrent" ? "BitTorrent" : "HTTPS") : serverName(d.serverId)].filter(Boolean).join(" · ")}</div>
                  {details && <div className="text-xs text-muted">{details}</div>}
                  <div className={d.status === "failed" ? "mt-1 truncate text-xs text-danger" : "mt-1 truncate text-xs text-faint"}>{describeDownload(d, wifi === true && !downloads.some(item => item.status === "downloading"))}</div>
                  {d.status !== "done" && (
                    <div className="mt-2 h-1.5 overflow-hidden rounded-full bg-surface-2" role="progressbar" aria-valuenow={progress == null ? undefined : Math.round(progress * 100)} aria-label={t("{title} progress", { title: d.title })}>
                      <div className="accent-gradient h-full transition-[width]" style={{ width: `${(progress ?? 0) * 100}%` }} />
                    </div>
                  )}
                </div>
                <div className="flex shrink-0 items-center gap-1">
                  {d.status === "done" && (
                    <Button variant="primary" icon={Play} onClick={() => void play(d)}>
                      {t("Play")}
                    </Button>
                  )}
                  {(d.status === "downloading" || d.status === "queued") && <IconButton icon={Pause} label={t("Pause {title}", { title: d.title })} onClick={() => void act(() => backend.pauseDownload(d.id))} />}
                  {(d.status === "paused" || d.status === "failed") && <IconButton icon={RotateCcw} label={t("Resume {title}", { title: d.title })} onClick={() => void act(() => backend.resumeDownload(d.id))} />}
                  <IconButton
                    icon={Trash2}
                    label={t("Remove {name}", { name: d.title })}
                    onClick={() => {
                      const prompt = d.streamLocation
                        ? t("Delete the downloaded copy of “{title}” from this device?", { title: d.title })
                        : t("Delete the downloaded copy of “{title}” from this computer? It stays on the server.", { title: d.title });
                      if (window.confirm(prompt)) void act(() => removeCopy(d.id));
                    }}
                  />
                </div>
              </li>
            );
          })}
        </ul>
      )}
    </>
  );
}
