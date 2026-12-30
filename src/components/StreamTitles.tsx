import { useEffect, useRef, useState } from "react";
import { useNavigate } from "react-router";
import { Bookmark, BookmarkCheck, LoaderCircle, Popcorn } from "lucide-react";
import { useLoad } from "@/hooks/useLoad";
import { t } from "@/i18n";
import { formatTime } from "@/lib/format";
import { episodeCode } from "@/services/openStreams";
import { VersionPicker } from "./VersionPicker";
import { episodeKey, quickPlay, type LibraryStream } from "@/services/streamLibrary";
import { backend } from "@/services/backend";
import { parseStreamTitle } from "@/services/streamResume";
import { playDownloaded } from "@/stores/player";
import { useSettings } from "@/stores/settings";
import { toast } from "@/stores/toasts";
import type { StreamTitle } from "@/types/api";
import { StreamPoster } from "./StreamPoster";
import { Button, ErrorState, Section } from "./ui";

export function SaveStreamTitle({ item, onSave }: { item: StreamTitle; onSave?: () => void }) {
  const { data, error, reload } = useLoad(() => backend.streamTitles(item.location), [item.location]);
  const [busy, setBusy] = useState(false);
  const saved = !!data?.some((s) => s.location === item.location);
  const series = parseStreamTitle(item.location)?.type === "series";

  const toggle = async () => {
    setBusy(true);
    try {
      await backend.setStreamTitle(item, !saved);
      if (!saved) onSave?.();
      await reload();
      toast.info(saved ? t("Removed from library") : series ? t("Saved to TV Shows") : t("Saved to Movies"));
    } catch (e) {
      toast.error((e as Error).message);
    } finally { setBusy(false); }
  };

  if (error) return <ErrorState error={error} onRetry={reload} />;
  return (
    <Button className="border border-line"
      icon={busy ? LoaderCircle : saved ? BookmarkCheck : Bookmark}
      disabled={!data || busy} aria-pressed={saved} onClick={() => void toggle()}>
      {saved
        ? series ? t("Remove from TV Shows") : t("Remove from Movies")
        : series ? t("Save series to TV Shows") : t("Save to Movies")}
    </Button>
  );
}

export function StreamTitles({ items, reload }: { items: LibraryStream[]; reload?: () => Promise<void> }) {
  if (!items.length) return null;
  return (
    <Section title={t("From Streams")}>
      <div className="grid grid-cols-[repeat(auto-fill,minmax(145px,1fr))] gap-x-4 gap-y-6 phone:grid-cols-2">
        {items.map((item) => <TitleCard key={item.location} item={item} reload={reload} />)}
      </div>
    </Section>
  );
}

function TitleCard({ item, reload }: { item: LibraryStream; reload?: () => Promise<void> }) {
  const navigate = useNavigate();
  const online = useSettings((s) => s.settings?.metadata.online_lookup);
  const [busy, setBusy] = useState(false);
  const { location, title, year, poster, episode, resume, total, completed } = item;
  const series = parseStreamTitle(location)?.type === "series";
  const progress = resume?.durationMs ? resume.positionMs / resume.durationMs : total ? (completed ?? 0) / total : 0;
  const playable = episodeKey(item);
  const pending = useRef<AbortController | null>(null);
  useEffect(() => () => { pending.current?.abort(); }, [playable]);
  const time = resume && formatTime(resume.positionMs / 1000);
  const status = [
    episode && episodeCode(episode.season, episode.episode),
    time && resume?.durationMs ? t("{position} of {duration}", { position: time, duration: formatTime(resume.durationMs / 1000) }) : time,
  ].filter(Boolean).join(" · ");

  const start = async () => {
    pending.current?.abort();
    const request = new AbortController();
    pending.current = request;
    setBusy(true);
    try {
      if (playable) {
        const key = playable;
        const copies = await backend.downloads().catch(() => []);
        if (request.signal.aborted) return;
        const copy = copies.find(d => d.streamLocation === key && d.status === "done");
        if (copy) {
          await playDownloaded(copy.id, key);
          if (!request.signal.aborted) navigate("/player");
          return;
        }
      }
      navigate("/streams", { state: { streamTitle: quickPlay(item) } });
    } catch (e) {
      if (!request.signal.aborted) toast.error((e as Error).message);
    } finally {
      if (pending.current === request) {
        pending.current = null;
        setBusy(false);
      }
    }
  };

  const save = async () => {
    setBusy(true);
    try {
      await backend.setStreamTitle({ location, title, year, poster }, true);
      await reload?.();
      toast.info(series ? t("Saved to TV Shows") : t("Saved to Movies"));
    } catch (e) {
      toast.error((e as Error).message);
    } finally { setBusy(false); }
  };

  return (
    <div className="relative min-w-0 self-start">
      <button type="button" aria-label={t("Open {title}", { title })}
        className="group w-full rounded-xl text-left focus-visible:outline-2 focus-visible:outline-accent"
        onClick={() => navigate("/streams", { state: { streamTitle: item } })}>
        <div className="relative overflow-hidden rounded-xl ring-1 ring-line group-hover:ring-accent">
          <StreamPoster captioned src={online ? poster ?? undefined : undefined} title={title} />
          {!item.automatic && <span className="absolute top-2 right-2 rounded-full bg-black/75 p-2 text-accent"><BookmarkCheck size={16} aria-hidden /></span>}
          {progress > 0 && (
            <span className="absolute inset-x-0 bottom-0 h-1.5 bg-black/65">
              <span className="accent-gradient block h-full" style={{ width: Math.min(100, progress * 100) + "%" }} />
            </span>
          )}
        </div>
        <span className="mt-2 line-clamp-2 text-sm font-semibold">{title}</span>
        {status && <span className="mt-1 block text-xs text-accent tabular-nums">{status}</span>}
        <span className="mt-1 flex items-center gap-1.5 text-xs text-muted">
          <Popcorn size={13} aria-hidden />
          {total ? t("{seen} of {total} episodes watched", { seen: completed ?? 0, total })
            : item.automatic && !status && item.watchedWithoutCatalogue ? t("Continue watching")
            : [year, series ? t("TV series") : t("Film")].filter(Boolean).join(" · ")}
        </span>
      </button>
      {(!series || episode || total == null || !total) && (
        <Button className="mt-2 w-full text-xs" disabled={busy} aria-label={series ? undefined : t("Play {name}", { name: title })} onClick={() => void start()}>
          {resume ? t("Resume") : series ? t("Play next episode") : t("Play")}
        </Button>
      )}
      {playable && <VersionPicker location={playable} title={title + (episode ? " · " + episodeCode(episode.season, episode.episode) : "")} reload={reload} />}
      {item.localId && <Button className="mt-2 w-full text-xs" onClick={() => navigate("/item/" + item.localId)}>
        {t("Open local copy")}
      </Button>}
      {item.automatic && (
        <button type="button" disabled={busy} onClick={() => void save()}
          className="absolute top-2 right-2 grid size-11 place-items-center rounded-full bg-black/80 text-white hover:text-accent focus-visible:outline-2 focus-visible:outline-accent"
          aria-label={series ? t("Save entire series {title} to TV Shows", { title }) : t("Save {title} to Movies", { title })}
          title={series ? t("Save series to TV Shows") : t("Save to Movies")}>
          {busy ? <LoaderCircle size={19} className="animate-spin" aria-hidden /> : <Bookmark size={19} aria-hidden />}
        </button>
      )}
    </div>
  );
}
