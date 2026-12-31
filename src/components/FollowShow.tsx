import { lazy, Suspense, useEffect, useRef, useState } from "react";
import { useNavigate } from "react-router";
import { Bell, BellOff, CalendarDays, Check, LoaderCircle, Plus } from "lucide-react";
import { t, tn } from "@/i18n";
import { forgetShow, saveShow, setAlerts, useFollows } from "@/services/followedShows";
import { seriesKey, type CalendarEpisode, type FollowedShow, type ShowInfo } from "@/services/seriesCalendar";
import { toast } from "@/stores/toasts";
import { Dialog } from "./Dialog";
import { Button, IconButton } from "./ui";

const Calendar = lazy(() => import("./ShowCalendar"));

export function showCount(left: number) {
  return left ? tn(left, "{n} episode left", "{n} episodes left") : t("All available episodes watched");
}

export function useOpenShow() {
  const navigate = useNavigate();
  return (show: FollowedShow, episode?: CalendarEpisode) => {
    const { source } = show;
    if (source.kind === "stream") {
      const streamTitle = { title: show.title, year: show.year, poster: show.poster, location: source.location,
        episode: episode && { season: episode.season, episode: episode.episode } };
      navigate("/streams", { state: { streamTitle, calendar: true } });
    } else if (source.server !== undefined) {
      const search = new URLSearchParams({ library: String(source.libraryId) });
      if (episode?.itemId) search.set("item", String(episode.itemId));
      else search.set("trail", JSON.stringify([[source.id + ":show", show.title]]));
      navigate("/remote/" + source.server + "?" + search);
    } else navigate("/item/" + (episode?.itemId ?? source.id));
  };
}

export function CalendarButton({ compact = false }: { compact?: boolean }) {
  const [open, setOpen] = useState(false);
  const unread = useFollows(s => s.shows.reduce((count, show) => count + show.episodes.filter(e => e.unread).length, 0));
  const label = t("Episode calendar");
  const close = () => setOpen(false);
  return <>
    <span className="relative inline-flex">
      {compact ? <IconButton label={label} icon={CalendarDays} onClick={() => setOpen(true)} />
        : <Button icon={CalendarDays} onClick={() => setOpen(true)}>{label}</Button>}
      {!!unread && <span className="pointer-events-none absolute -top-1 -right-1 min-w-5 rounded-full bg-accent px-1 text-center text-xs font-bold text-black"
        aria-label={tn(unread, "{n} new episode available", "{n} new episodes available")}>{unread}</span>}
    </span>
    <Dialog open={open} title={label} onClose={close}>
      <Suspense fallback={<span role="status">{t("Loading…")}</span>}>
        <Calendar close={close} />
      </Suspense>
    </Dialog>
  </>;
}

export function AlertButton({ show }: { show: FollowedShow }) {
  const id = seriesKey(show.source);
  return <IconButton icon={show.notify ? Bell : BellOff} active={show.notify}
    label={show.notify ? t("Turn off alerts for {title}", { title: show.title }) : t("Notify me about new episodes of {title}", { title: show.title })}
    onClick={() => {
      if (setAlerts(id, !show.notify)) toast.info(show.notify ? t("Episode alerts off") : t("Kinora will notify you here when new episodes arrive."));
    }} />;
}

export function FollowShow({ info, episodes, disabled = false }: {
  info: ShowInfo; episodes?: CalendarEpisode[]; disabled?: boolean;
}) {
  const id = seriesKey(info.source);
  const show = useFollows(s => s.shows.find(row => seriesKey(row.source) === id));
  const [busy, setBusy] = useState(false);
  const pending = useRef<AbortController | null>(null);
  useEffect(() => {
    setBusy(false);
    return () => pending.current?.abort();
  }, [id]);
  const toggle = async () => {
    if (show) {
      if (forgetShow(id)) toast.info(t("Stopped following {title}", { title: show.title }));
      return;
    }
    const owner = new AbortController();
    pending.current = owner;
    setBusy(true);
    try {
      const data = episodes ? { info, episodes } : await (await import("@/services/refreshShows")).fetchShow(info, owner.signal);
      if (owner.signal.aborted) return;
      saveShow(data.info, data.episodes, "follow");
    } catch {
      if (!owner.signal.aborted) toast.error(t("Could not load this show's episodes. Try again."));
    } finally { if (!owner.signal.aborted) setBusy(false); }
  };
  return <span className="inline-flex items-center gap-1">
    <Button className="border border-line" aria-pressed={!!show} icon={busy ? LoaderCircle : show ? Check : Plus}
      disabled={busy || (disabled && !show)} onClick={() => void toggle()}>{show ? t("Following") : t("Follow show")}</Button>
    {show && <AlertButton show={show} />}
  </span>;
}
