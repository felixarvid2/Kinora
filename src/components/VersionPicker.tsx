import { useState } from "react";
import { useNavigate } from "react-router";
import { HardDrive, Layers, Popcorn, Download } from "lucide-react";
import { t } from "@/i18n";
import { backend } from "@/services/backend";
import { formatTime } from "@/lib/format";
import { useLoad } from "@/hooks/useLoad";
import { useOpenHistory } from "@/hooks/useOpenHistory";
import { playCatalogueStream, playDownloaded, playLocalCut } from "@/stores/player";
import { toast } from "@/stores/toasts";
import type { SavedStream } from "@/types/api";
import { Button, ErrorState } from "./ui";
import { Dialog } from "./Dialog";

interface Props { location: string; title: string; reload?: () => Promise<void> }

export function VersionPicker(props: Props) {
  const [open, setOpen] = useState(false);
  return <>
    <Button className="mt-2 w-full text-xs" variant="ghost" icon={Layers} onClick={() => setOpen(true)}>
      {t("Choose version")}
    </Button>
    {open && <Versions key={props.location} {...props} close={() => setOpen(false)} />}
  </>;
}

function Versions({location, title, close, reload}: Props & {close: () => void}) {
  const choose = useOpenHistory({chooseSource: true});
  const navigate = useNavigate();
  const [busy, setBusy] = useState(false);
  const versions = useLoad(async () => {
    const [local, downloads, saved] = await Promise.all([
      backend.catalogueVersions(location), backend.downloads(), backend.savedStreams(location),
    ]);
    return { local, downloads: downloads.filter(d => d.streamLocation === location && d.status === "done"),
      saved: saved.filter(s => s.location === location) };
  }, [location]);
  const play = async (action: () => Promise<unknown>) => {
    setBusy(true);
    try {
      await action();
      close();
      navigate("/player");
    } catch (e) { toast.error((e as Error).message); }
    finally { setBusy(false); }
  };
  const remove = async (stream: SavedStream) => {
    try {
      await backend.removeSavedStream(stream.location);
      await versions.reload();
      await reload?.();
    } catch (e) { toast.error((e as Error).message); }
  };
  return <Dialog open title={t("Choose version")} onClose={close}>
    <p className="mb-3 break-words font-semibold">{title}</p>
    <div className="flex flex-col gap-3">
      {versions.error && <ErrorState error={versions.error} onRetry={versions.reload} />}
      {!versions.data && !versions.error && <p role="status">{t("Loading…")}</p>}
      {versions.data?.local.map(file =>
        <button className="flex items-center gap-3 rounded-xl bg-surface-2 p-3 text-left hover:bg-surface-3" key={file.fileId}
          disabled={busy} onClick={() => void play(() => playLocalCut(location, file.fileId, title))}>
          <HardDrive size={19} className="shrink-0 text-accent" />
          <span className="min-w-0 break-all text-sm">
            <span className="mb-1 block text-xs text-muted">
              {[t("Local file"), file.height && file.height + "p", file.durationMs && formatTime(file.durationMs / 1000)].filter(Boolean).join(" · ")}
            </span>
            {file.title}
          </span>
        </button>)}
      {versions.data?.downloads.map(copy =>
        <Button key={copy.id} className="justify-start" disabled={busy} icon={Download}
          onClick={() => void play(() => playDownloaded(copy.id, location))}>
          {t("Downloaded")}<span className="truncate">{copy.streamFilename || copy.title}</span>
        </Button>)}
      {versions.data?.saved.map(stream => <div key={stream.location} className="flex flex-wrap gap-2">
        {stream.source && <Button icon={Popcorn} disabled={busy} onClick={() => void play(async () => {
          const result = await playCatalogueStream({ ...stream, source: stream.source!, torrent: stream.kind === "torrent",
            images: [stream.poster ?? undefined] }, new AbortController().signal);
          if (!result) throw new Error(t("The saved source could not be opened. Choose another source."));
        })}>{t("Saved source")} · {stream.quality}</Button>}
        <Button variant="ghost" disabled={busy} onClick={() => void remove(stream)}>{t("Remove saved source")}</Button>
      </div>)}
      <Button variant="primary" icon={Popcorn} disabled={busy} onClick={() => void choose(location, title).then(close)}>
        {t("Choose another source")}
      </Button>
    </div>
  </Dialog>;
}
