import { useEffect, useRef, useState } from "react";
import { useNavigate } from "react-router";
import { BookmarkCheck, CircleCheck, Download, ListVideo, LoaderCircle, Play } from "lucide-react";
import { useDownloads } from "@/hooks/useDownloads";
import { playOffline, useOpenHistory } from "@/hooks/useOpenHistory";
import { t } from "@/i18n";
import { backend } from "@/services/backend";
import { playCatalogueStream } from "@/stores/player";
import { canDownload } from "@/services/savedStreams";
import { useSettings } from "@/stores/settings";
import { toast } from "@/stores/toasts";
import type { SavedStream } from "@/types/api";
import { StreamPoster } from "./StreamPoster";
import { IconButton, Section } from "./ui";

interface Props {
  items: SavedStream[];
  reload: () => Promise<void>;
  row?: boolean;
}

export function SavedStreams({ items, reload, row }: Props) {
  const navigate = useNavigate();
  const sources = useOpenHistory({ chooseSource: true });
  const downloads = useDownloads();
  const online = useSettings((s) => s.settings?.metadata.online_lookup);
  const [busy, setBusy] = useState<string | null>(null);
  const opening = useRef<AbortController | null>(null);
  useEffect(() => () => opening.current?.abort(), []);

  const copyFor = (item: SavedStream) => downloads.data?.find((d) => d.streamLocation === item.location);

  const download = async (item: SavedStream) => {
    if (!item.source) return sources(item.location, item.title);
    setBusy(item.location);
    try {
      await backend.downloadStream(item, item.source);
      toast.success(t("Added to Downloads"));
      await downloads.reload();
    } catch (e) {
      toast.error((e as Error).message);
    } finally {
      setBusy(null);
    }
  };

  const play = async (item: SavedStream) => {
    const copy = copyFor(item);
    const request = new AbortController();
    opening.current = request;
    setBusy(item.location);
    try {
      if (copy?.status === "done" && await playOffline(copy.id, item.location)) {
        if (!request.signal.aborted) navigate("/player");
        return;
      }
      if (!item.source) return await sources(item.location, item.title);
      const result = await playCatalogueStream({
        ...item, source: item.source, torrent: item.kind === "torrent", images: [item.poster ?? undefined],
      }, request.signal);
      if (result && !request.signal.aborted) navigate("/player");
    } catch {
      if (request.signal.aborted) return;
      toast.info(t("The saved source could not be opened. Choose another source."));
      await sources(item.location, item.title);
    } finally {
      setBusy(null);
    }
  };

  const remove = async (item: SavedStream) => {
    try {
      await backend.removeSavedStream(item.location);
      await reload();
      toast.info(t("Removed from library"));
    } catch (e) {
      toast.error((e as Error).message);
    }
  };

  if (!items.length) return null;
  return (
    <Section title={t("Saved streams")}>
      <div className={row ? "flex snap-x gap-4 overflow-x-auto pb-3" : "grid grid-cols-[repeat(auto-fill,minmax(145px,1fr))] gap-x-4 gap-y-6 phone:grid-cols-2"}>
        {items.map((item) => {
          const copy = copyFor(item);
          const offline = copy?.status === "done";
          return (
            <div key={item.location} className={row ? "relative w-36 shrink-0 snap-start" : "relative min-w-0"}>
              <button type="button" className="group block w-full rounded-xl text-left" disabled={busy !== null}
                aria-label={t("Play {name}", { name: item.title })} onClick={() => void play(item)}>
                <div className="relative overflow-hidden rounded-xl">
                  <StreamPoster captioned src={online ? item.poster ?? undefined : undefined} title={item.title} />
                  <div className="absolute inset-x-0 bottom-0 flex items-end justify-between bg-gradient-to-t from-black/85 to-transparent px-2 pt-10 pb-2 text-white">
                    <span className="rounded bg-black/50 px-1.5 py-1 text-xs">{(offline ? copy.streamKind : item.kind) === "torrent" ? "BitTorrent" : "HTTPS"}</span>
                    <span className="flex size-8 items-center justify-center rounded-full bg-black/60 group-hover:bg-accent">
                      {busy === item.location ? <LoaderCircle size={16} className="animate-spin" /> : <Play size={16} fill="currentColor" />}
                    </span>
                  </div>
                </div>
                <span className="mt-2 line-clamp-2 text-sm font-semibold">{item.title}</span>
                <span className="text-xs text-muted">{[item.year, offline ? copy.subtitle : item.quality, offline && t("Available offline")].filter(Boolean).join(" · ")}</span>
              </button>
              <div className="absolute inset-x-1 top-1 flex justify-between">
                <IconButton icon={ListVideo} className="bg-black/70 text-white" label={t("Sources for {title}", { title: item.title })}
                  onClick={() => void sources(item.location, item.title)} />
                {(copy || (item.source && canDownload(item.kind, item.source))) && (
                  <IconButton icon={offline ? CircleCheck : Download} className={offline ? "bg-black/70 text-accent!" : "bg-black/70 text-white"}
                    label={copy ? t("Manage download for {name}", { name: item.title }) : t("Download {name}", { name: item.title })}
                    disabled={busy !== null} onClick={() => copy ? navigate("/downloads") : void download(item)} />
                )}
                <IconButton icon={BookmarkCheck} className="bg-black/70 text-accent!" label={t("Remove {name} from library", { name: item.title })}
                  disabled={busy === item.location} onClick={() => void remove(item)} />
              </div>
            </div>
          );
        })}
      </div>
    </Section>
  );
}
