import { create } from "zustand";
import { t, tn } from "@/i18n";
import { profileKey } from "@/lib/profile";
import { toast } from "@/stores/toasts";
import { episodeNumberKey, upcoming } from "./episodeDates";
import { readShow, reconcileShow, seriesKey, type CalendarEpisode, type FollowedShow, type ShowInfo } from "./seriesCalendar";
import { backend } from "./backend";
import { profileChanged } from "./profileQueue";

const storage = profileKey("kinora.followedShows.v1");
export function readFollows() {
  const valid = new Map<string, FollowedShow>();
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(storage) ?? "[]");
    if (Array.isArray(saved)) for (const raw of saved) {
      const show = readShow(raw);
      if (show) valid.set(seriesKey(show.source), show);
    }
  } catch { /* Leave a damaged or unavailable storage area untouched. */ }
  return [...valid.values()];
}

export const useFollows = create<{ shows: FollowedShow[]; pending: string[]; failed: string[] }>(() => ({
  shows: readFollows(), pending: [], failed: [],
}));

export const getShow = (id: string) => useFollows.getState().shows.find(s => seriesKey(s.source) === id);

function persist(shows: FollowedShow[], silent = false) {
  try {
    localStorage.setItem(storage, JSON.stringify(shows));
    useFollows.setState({ shows });
    return true;
  } catch {
    // Don't report a successful change if the WebView storage is full.
    if (!silent) toast.error(t("Could not save your followed shows. Check the free space on this device."));
    return false;
  }
}

export function forgetShow(id: string) {
  const { shows, failed } = useFollows.getState();
  cancelRefresh(id);
  if (!persist(shows.filter(show => seriesKey(show.source) !== id))) return false;
  useFollows.setState({ failed: failed.filter(key => key !== id) });
  return true;
}

export function setAlerts(id: string, notify: boolean) {
  return persist(useFollows.getState().shows.map(show => seriesKey(show.source) !== id ? show : {
    ...show, notify, episodes: show.episodes.map(ep => ({ ...ep, unread: undefined })),
  }));
}

export function clearAlerts() {
  persist(useFollows.getState().shows.map(show => ({
    ...show, episodes: show.episodes.map(ep => ({ ...ep, unread: undefined })),
  })));
}

function publishEpisodes(show: FollowedShow, now: Date) {
  if (show.source.kind !== "stream") return;
  const { title, year, poster, source: { location } } = show;
  const episodes: [number, number][] = show.episodes.filter(e => !upcoming(e, now)).map(e => [e.season, e.episode]);
  if (episodes.length) void backend.rememberStreamCatalogue({ location, title, year, poster, episodes })
    .then(() => profileChanged()).catch(() => { /* The calendar copy is independent of playback history. */ });
}

/** Only an explicit follow can create a new entry. Refreshes cannot bring
 * back an unfollowed show or turn notifications back on. */
export function saveShow(info: ShowInfo, episodes: CalendarEpisode[], mode: "follow" | "refresh" | "clock", now = new Date()) {
  const id = seriesKey(info.source);
  const old = getShow(id);
  if ((mode === "follow") === !!old) return false;
  const update = reconcileShow(info, episodes, old, now);
  if (!update) {
    if (mode === "follow") toast.error(t("This show has no usable catalogue identifier."));
    return false;
  }
  const { show, arrived } = update;
  if (mode === "clock" && old) show.checkedAt = old.checkedAt;
  const { shows } = useFollows.getState();
  if (!persist(old ? shows.map(s => s === old ? show : s) : [show, ...shows], mode !== "follow")) return false;
  if (mode === "follow" || arrived || old?.episodes.length !== show.episodes.length) publishEpisodes(show, now);
  if (arrived && show.notify) toast.info(show.title + " · " +
    tn(arrived, "{n} new episode available", "{n} new episodes available"));
  return true;
}

export function checkAirDates(now = new Date()) {
  for (const show of useFollows.getState().shows) {
    if (show.episodes.some(e => e.availableAt === undefined && !upcoming(e, now))) {
      saveShow(show, show.episodes, "clock", now);
    }
  }
}

export async function syncWatched(location?: string) {
  const shows = useFollows.getState().shows;
  const matching = shows.filter(s => s.source.kind === "stream" &&
    (!location || location === s.source.location || location.startsWith(s.source.location + "/")));
  if (!matching.length) return;
  const progress = await backend.streamActivity().catch(() => null);
  if (!progress) return;
  const watched = new Set(progress.playback.filter(p => p.watched).map(p => p.location));
  let changed = false;
  const next = useFollows.getState().shows.map(show => {
    const { source } = show;
    if (source.kind !== "stream" || !matching.includes(show)) return show;
    const episodes = show.episodes.map(ep => {
      const seen = watched.has(source.location + "/" + episodeNumberKey(ep));
      if (seen === !!ep.watched) return ep;
      changed = true;
      return { ...ep, watched: seen, unread: seen ? undefined : ep.unread };
    });
    return { ...show, episodes };
  });
  if (changed) persist(next, true);
}

const running = new Map<string, AbortController>();
const retryAfter = new Map<string, number>();
let generation = 0;
function cancelRefresh(id: string) {
  running.get(id)?.abort();
  running.delete(id);
  retryAfter.delete(id);
  useFollows.setState(state => ({ pending: state.pending.filter(k => k !== id) }));
}

export function cancelRefreshes() {
  generation++;
  for (const id of running.keys()) cancelRefresh(id);
}

// When one episode ends, only update the corresponding show. A manual
// change on a season or series must also update its children.
export async function refreshLibraryEpisode(item: number, kind = "episode", parent?: number | null, server?: number) {
  const match = useFollows.getState().shows.find(({ source, episodes }) => source.kind === "library" && source.server === server &&
    (kind === "show" ? source.id === item : kind === "season" ? source.id === parent :
      kind === "episode" && episodes.some(ep => ep.itemId === item)));
  if (!match) return;
  const id = seriesKey(match.source);
  cancelRefresh(id);
  await refreshShows("manual", true, false, id);
}

export async function refreshShows(mode: "auto" | "scan" | "manual", network: boolean, lookup: boolean, only?: string) {
  const work = useFollows.getState().shows.filter(({ source, checkedAt }) => {
    if (only && seriesKey(source) !== only) return false;
    if (source.kind === "stream" && (!network || !lookup)) return false;
    if (source.kind === "library" && source.server !== undefined && (!network || (!lookup && mode !== "manual"))) return false;
    const id = seriesKey(source);
    if (running.has(id)) return false;
    if (mode === "manual" || (mode === "scan" && source.kind === "library" && source.server === undefined)) return true;
    const interval = source.kind === "stream" ? 6 * 3600000 : 3600000;
    return (Date.now() - checkedAt >= interval || checkedAt > Date.now()) && (retryAfter.get(id) ?? 0) <= Date.now();
  });
  if (!work.length) return;
  const run = generation;
  const loaders = await import("./refreshShows").catch(() => null);
  if (!loaders) {
    if (mode === "manual") toast.error(t("Could not load this show's episodes. Try again."));
    return;
  }
  // Bound requests, especially when an account follows many series.
  const worker = async () => {
    for (let show = work.shift(); show; show = work.shift()) {
      if (generation !== run) break;
      const id = seriesKey(show.source);
      if (getShow(id) !== show || running.has(id)) continue;
      const owner = new AbortController();
      running.set(id, owner);
      useFollows.setState(state => ({ pending: [...state.pending, id] }));
      const timer = setTimeout(() => owner.abort(), 30000);
      let success = false;
      try {
        const { info, episodes } = await Promise.race([
          loaders.fetchShow(show, owner.signal),
          new Promise<never>((_, reject) => owner.signal.addEventListener("abort", () => reject(owner.signal.reason), { once: true })),
        ]);
        owner.signal.throwIfAborted();
        const current = getShow(id);
        if (!current || current.checkedAt > show.checkedAt) {
          success = true;
          continue;
        }
        success = saveShow(info, episodes, "refresh");
      } catch {
        // Keep the last complete schedule through network/provider failures.
      } finally {
        clearTimeout(timer);
        if (running.get(id) === owner) {
          running.delete(id);
          if (!success) retryAfter.set(id, Date.now() + 10 * 60000);
          else retryAfter.delete(id);
          useFollows.setState(({ failed, pending }) => ({
            pending: pending.filter(k => k !== id),
            failed: [...failed.filter(k => k !== id), ...(!success ? [id] : [])],
          }));
        }
      }
    }
  };
  await Promise.all([worker(), worker()]);
}
