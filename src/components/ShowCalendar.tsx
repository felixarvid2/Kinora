import { useMemo, useState } from "react";
import { Bell, ChevronLeft, ChevronRight, RefreshCw, X } from "lucide-react";
import { useOnline } from "@/hooks/useOnline";
import { locale, t } from "@/i18n";
import { localDay, upcoming } from "@/services/episodeDates";
import { clearAlerts, forgetShow, refreshShows, useFollows } from "@/services/followedShows";
import { episodeCode } from "@/services/openStreams";
import { remaining, schedule, seriesKey, type CalendarEpisode, type FollowedShow } from "@/services/seriesCalendar";
import { useSettings } from "@/stores/settings";
import { AlertButton, showCount, useOpenShow } from "./FollowShow";
import { Button, IconButton } from "./ui";

function firstOfMonth(date: Date, offset = 0) {
  return new Date(date.getFullYear(), date.getMonth() + offset, 1, 12);
}

export default function ShowCalendar({ close }: { close: () => void }) {
  const { shows, pending, failed } = useFollows();
  const open = useOpenShow();
  const online = useOnline();
  const lookup = !!useSettings(s => s.settings?.metadata.online_lookup);
  const [month, setMonth] = useState(() => firstOfMonth(new Date()));
  const start = localDay(month).slice(0, 7);
  const today = localDay();
  const dates = useMemo(() => schedule(shows), [shows]);
  const entries = dates.filter(e => e.day.startsWith(start + "-"));
  const next = dates.find(e => e.day > today && !e.day.startsWith(start + "-"));
  const unread = shows.flatMap(show => show.episodes.filter(e => e.unread).map(episode => ({ show, episode })));
  const canRefresh = shows.some(({ source }) => source.kind === "stream" ? online && lookup : source.server === undefined || online);
  const go = (show: FollowedShow, episode?: CalendarEpisode) => {
    close();
    open(show, episode && !upcoming(episode) ? episode : undefined);
  };
  function entry(show: FollowedShow, ep: CalendarEpisode) {
    const code = episodeCode(ep.season, ep.episode);
    return <button type="button" key={seriesKey(show.source) + "/" + code}
      className="flex w-full items-center gap-3 rounded-xl bg-surface-2 px-3 py-2 text-left hover:bg-surface-3"
      onClick={() => go(show, ep)}>
      <span className="min-w-0 flex-1">
        <span className="block truncate text-sm font-medium">{show.title}</span>
        <span className="block truncate text-xs text-muted">{code}{ep.title && " · " + ep.title}</span>
      </span>
      <span className="shrink-0 text-xs text-accent">{ep.watched ? t("Watched") : ep.released && ep.released.length > 10
        ? new Date(ep.released).toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" })
        : upcoming(ep) ? t("Upcoming") : t("Released")}</span>
    </button>;
  }
  return <>
    {!shows.length ? <p className="text-sm text-muted">{t("Follow a show in TV Shows, Streams or a server library to see new episodes here.")}</p> : <>
      {unread.length > 0 && <section className="mb-5 space-y-2">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h3 className="inline-flex items-center gap-2 font-semibold"><Bell size={16} />{t("New episodes")}</h3>
          <Button variant="ghost" onClick={clearAlerts}>{t("Mark alerts as read")}</Button>
        </div>
        {unread.map(({ show, episode }) => entry(show, episode))}
      </section>}
      <div className="flex items-center justify-between gap-1">
        <IconButton icon={ChevronLeft} label={t("Previous month")} onClick={() => setMonth(firstOfMonth(month, -1))} />
        <h3 className="text-center font-semibold capitalize" aria-live="polite">
          {month.toLocaleDateString(locale(), { year: "numeric", month: "long" })}
        </h3>
        <IconButton icon={ChevronRight} label={t("Next month")} onClick={() => setMonth(firstOfMonth(month, 1))} />
      </div>
      {start !== today.slice(0, 7) && <Button variant="ghost" onClick={() => setMonth(firstOfMonth(new Date()))}>{t("This month")}</Button>}
      <div className="mt-2 space-y-2">
        {entries.map(({ day, show, episode }, index) => <div key={day + seriesKey(show.source) + "/" + episodeCode(episode.season, episode.episode)}>
          {day !== entries[index - 1]?.day && <h4 className="pt-2 pb-1 text-sm font-medium text-muted">
            <time dateTime={day} className={day === today ? "text-accent" : ""}>
              {day === today && t("Today") + " · "}
              {new Date(day + "T12:00").toLocaleDateString(locale(), { day: "numeric", month: "short", weekday: "long" })}
            </time>
          </h4>}
          {entry(show, episode)}
        </div>)}
        {!entries.length && <div className="space-y-2 rounded-xl border border-dashed border-line p-4 text-center text-sm text-muted">
          <p>{t("No announced dates this month.")}</p>
          {next && <Button variant="ghost" onClick={() => setMonth(firstOfMonth(new Date(next.day + "T12:00")))}>
            {t("Next premiere on {date}", { date: new Date(next.day + "T12:00").toLocaleDateString(locale()) })}
          </Button>}
        </div>}
      </div>
      <div className="mt-6 flex items-center justify-between gap-2 border-t border-line pt-3">
        <h3 className="font-semibold">{t("Followed shows")}</h3>
        <IconButton icon={RefreshCw} label={t("Refresh shows")} disabled={!canRefresh || !!pending.length}
          className={pending.length ? "animate-spin" : ""} onClick={() => void refreshShows("manual", online, lookup)} />
      </div>
      <p className="mb-2 text-xs text-muted">{t("Turn on the bell to see alerts here when Kinora checks for new episodes. Only announced dates appear in the calendar.")}</p>
      {!online && <p className="mb-2 text-xs text-muted">{t("Offline · Showing saved dates")}</p>}
      <ul className="divide-y divide-line">{shows.map(show => {
        const id = seriesKey(show.source);
        return <li key={id} className="flex items-center gap-1 py-1">
          <button type="button" className="min-w-0 flex-1 rounded-lg py-2 text-left hover:bg-surface-2" onClick={() => go(show)}>
            <span className="block truncate text-sm">{show.title}</span>
            <span className="block text-xs text-muted">{showCount(remaining(show).length)}</span>
            {failed.includes(id) && <span className="block text-xs text-warning" role="status">{t("Could not refresh. Saved dates are still available.")}</span>}
          </button>
          <AlertButton show={show} />
          <IconButton label={t("Stop following {title}", { title: show.title })} icon={X} onClick={() => forgetShow(id)} />
        </li>;
      })}</ul>
    </>}
  </>;
}
