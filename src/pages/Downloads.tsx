// Offline copies of items on Kinora servers: progress, pause and resume,
// play, remove.

import { useCallback, useEffect, useState } from "react";
import { Link, useNavigate } from "react-router";
import { Download as DownloadIcon, Pause, Play, RotateCcw, Trash2 } from "lucide-react";
import { Button, EmptyState, IconButton, PageHeader } from "@/components/ui";
import { Artwork } from "@/components/Media";
import { backend } from "@/services/backend";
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

export function describeDownload(d: Download): string {
  const received =
    d.sizeBytes && d.maxHeight == null
      ? t("{received} of {size}", { received: formatBytes(d.receivedBytes), size: formatBytes(d.sizeBytes) })
      : formatBytes(d.receivedBytes);
  const quality = d.maxHeight != null ? `${d.maxHeight}p · ` : "";
  switch (d.status) {
    case "done":
      return `${quality}${d.sizeBytes ? formatBytes(d.sizeBytes) : t("Downloaded")}`;
    case "downloading":
    case "queued":
      return d.maxHeight != null
        ? `${quality}${t("The server is converting it")} · ${Math.round((d.progress ?? 0) * 100)} %`
        : `${t("Downloading")} · ${received}`;
    case "paused":
      return d.maxHeight != null ? `${quality}${t("Paused")} · ${t("starts over when resumed")}` : `${t("Paused")} · ${received}`;
    case "failed":
      return `${t("Failed")} · ${d.error ?? t("unknown error")}`;
  }
}

/** Enough of an item for the artwork component. */
function asItem(d: Download): ItemSummary {
  return { id: d.itemId, title: d.title, kind: d.kind, poster: d.poster, parentTitle: null } as ItemSummary;
}

export function DownloadsPage() {
  const [downloads, setDownloads] = useState<Download[] | null>(null);
  const [servers, setServers] = useState<RemoteServer[]>([]);
  const navigate = useNavigate();

  const load = useCallback(() => {
    void backend
      .downloads()
      .then(setDownloads)
      .catch((e: Error) => {
        setDownloads([]);
        toast.error(e.message);
      });
  }, []);

  useEffect(() => {
    load();
    void backend.remoteServers().then(setServers).catch(() => undefined);
  }, [load]);

  // Refresh while something is downloading.
  const active = (downloads ?? []).some((d) => d.status === "downloading" || d.status === "queued");
  useEffect(() => {
    if (!active) return;
    const timer = setInterval(load, 1000);
    return () => clearInterval(timer);
  }, [active, load]);

  const act = async (f: () => Promise<unknown>) => {
    try {
      await f();
    } catch (e) {
      toast.error((e as Error).message);
    }
    load();
  };

  const play = async (d: Download) => {
    try {
      await backend.playDownload(d.id);
      navigate("/player");
    } catch (e) {
      toast.error((e as Error).message);
    }
  };

  const serverName = (id: number) => servers.find((s) => s.id === id)?.name ?? t("Kinora server");

  return (
    <>
      <PageHeader title={t("Downloads")} subtitle={t("Offline copies from your Kinora servers.")} />
      {downloads && downloads.length === 0 ? (
        <EmptyState
          icon={DownloadIcon}
          title={t("No downloads yet")}
          action={
            <Link to="/network">
              <Button variant="primary">{t("Open a Kinora server")}</Button>
            </Link>
          }
        >
          {t(
            "Open a film or episode on one of your Kinora servers (Network → Kinora servers) and choose Download to keep a copy on this computer. Copies play without the server; where you stop is sent to the server when it can be reached.",
          )}
        </EmptyState>
      ) : (
        <ul className="space-y-3" aria-label={t("Downloads")}>
          {(downloads ?? []).map((d) => {
            const progress = progressOfDownload(d);
            return (
              <li key={d.id} className="flex items-center gap-4 rounded-2xl border border-line bg-surface p-3 pr-4">
                <Artwork item={asItem(d)} className="w-14 shrink-0" />
                <div className="min-w-0 flex-1">
                  <div className="truncate text-sm font-semibold">{d.title}</div>
                  <div className="truncate text-xs text-muted">{[d.subtitle, serverName(d.serverId)].filter(Boolean).join(" · ")}</div>
                  <div className={d.status === "failed" ? "mt-1 truncate text-xs text-danger" : "mt-1 truncate text-xs text-faint"}>{describeDownload(d)}</div>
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
                      if (window.confirm(t("Delete the downloaded copy of “{title}” from this computer? It stays on the server.", { title: d.title }))) void act(() => backend.removeDownload(d.id));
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
