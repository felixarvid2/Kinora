import { rememberTrack, seriesTracks } from "@/services/seriesTracks";
import { debridError } from "@/services/debrid";
import { create } from "zustand";
import type { PlaybackSnapshot, PlayerCommand, QueueCommand, QueueView } from "@/types/api";
import { backend, on, PLAYER_ENDED_EVENT, PLAYER_ERROR_EVENT, PLAYER_STATE_EVENT, QUEUE_EVENT } from "@/services/backend";
import { openCatalogueStream, type Selection } from "@/services/savedStreams";
import { resolveNextEpisode, type EpisodeContext } from "@/services/streamEpisodes";
import { useSettings } from "./settings";
import { parseStreamLocation } from "@/services/streamResume";
import { toast } from "./toasts";
import { t, tn } from "@/i18n";

type CastTarget = Parameters<typeof backend.castStart>[0] & { quality: Parameters<typeof backend.castStart>[2] };

interface Upcoming {
  title?: string;
  location?: string;
  failed?: boolean;
}

interface PlayerStore {
  episode: EpisodeContext | null;
  upcoming: Upcoming | null;
  snapshot: PlaybackSnapshot | null;
  queue: QueueView | null;
  /** Why the player's state could not be read. */
  error: Error | null;
  /** Read the player's state and queue again. */
  refresh: () => Promise<void>;
  /** Start listening to backend player events. Returns a cleanup function. */
  connect: () => Promise<() => void>;
  open: (location: string, resume?: boolean) => Promise<boolean>;
  /** Play a library item (its best file). */
  playItem: (id: number, resume?: boolean) => Promise<boolean>;
  /** Play library items in this order (containers add everything in them). */
  playItems: (ids: number[], start?: number) => Promise<boolean>;
  playPlaylist: (id: number, start?: number) => Promise<boolean>;
  send: (command: PlayerCommand) => Promise<void>;
  queueCommand: (command: QueueCommand) => Promise<void>;
  /** Add library items after the current entry or at the end of the queue. */
  enqueue: (ids: number[], next: boolean) => Promise<void>;
  /** Previous entry, or back to the start when more than a few seconds in. */
  previous: () => Promise<void>;
}

/** "Resuming at 12:05" (minutes and seconds) for a resume position in seconds. */
function resumingAt(start: number): string {
  return t("Resuming at {time}", { time: `${Math.floor(start / 60)}:${String(Math.floor(start % 60)).padStart(2, "0")}` });
}

export const usePlayer = create<PlayerStore>((set, get) => ({
  episode: null,
  upcoming: null,
  snapshot: null,
  queue: null,
  error: null,

  refresh: async () => {
    try {
      const [snapshot, queue] = await Promise.all([backend.playerState(), backend.queueState()]);
      set({ snapshot, queue, error: null });
    } catch (e) {
      set({ error: e as Error });
    }
  },

  connect: async () => {
    await get().refresh();
    const offs = await Promise.all([
      useSettings.subscribe(({ settings }) => {
        if (!settings?.playback.preload_stream_episodes || !settings.playback.autoplay_stream_episodes) cancelPreload();
      }),
      on<PlaybackSnapshot>(PLAYER_STATE_EVENT, (snapshot) => {
        set({ snapshot, error: null });
        const { episode, queue } = get();
        if (episode) prepareNext(episode, queue, snapshot);
      }),
      on("cast-subtitles-missing", () => {
        toast.info(t("The TV did not load the subtitles. Try another track in Subtitles."));
      }),
      on<{ location: string; message: string }>(PLAYER_ERROR_EVENT, (e) => {
        const title = parseStreamLocation(e.location) && get().queue?.entries.find((entry) => entry.location === e.location)?.title;
        const name = title ?? e.location.split(/[\\/]/).pop() ?? e.location;
        const message = e.message.startsWith("rd_") ? debridError(new Error(e.message)) : e.message;
        toast.error(t("Could not play {name}: {message}", { name, message }));
      }),
      on<{ reason: string; location: string; cast?: CastTarget }>(PLAYER_ENDED_EVENT, ({ reason, location, cast }) => {
        const { episode, queue } = get();
        if (!episode || episode.location !== location) return;
        // Consume once, even if the player sends another end notification.
        set({ episode: null });
        if (reason === "eof" && canAdvance(queue, location)) void advance(episode, cast);
        else cancelPreload();
      }),
      on<QueueView>(QUEUE_EVENT, (queue) => {
        const { episode, upcoming } = get();
        const openingNext = upcoming?.location && current(queue) === upcoming.location;
        if (pending && !openingNext && !(pending.to && pending.to === current(queue)) && !canAdvance(queue, pending.from)) cancelAutoplay();
        if (upcoming?.failed && current(queue) !== current(get().queue)) cancelAutoplay();
        if (preload && !canAdvance(queue, preload.episode.location)) cancelPreload();
        if (episode && current(queue) !== episode.location) set({ episode: null });
        set({ queue });
      }),
    ]);
    return () => {
      offs.forEach((off) => off());
      cancelAutoplay();
    };
  },

  open: async (location, resume = true) => {
    try {
      const result = await backend.playerOpen(location, resume);
      if (result.start > 1) toast.info(resumingAt(result.start));
      return true;
    } catch (e) {
      toast.error((e as Error).message);
      return false;
    }
  },

  playItem: async (id, resume = true) => {
    try {
      const result = await backend.playItem(id, resume);
      if (result.start > 1) toast.info(resumingAt(result.start));
      return true;
    } catch (e) {
      toast.error((e as Error).message);
      return false;
    }
  },

  playItems: async (ids, start = 0) => {
    try {
      await backend.playItems(ids, start);
      return true;
    } catch (e) {
      toast.error((e as Error).message);
      return false;
    }
  },

  playPlaylist: async (id, start = 0) => {
    try {
      await backend.playPlaylist(id, start);
      return true;
    } catch (e) {
      toast.error((e as Error).message);
      return false;
    }
  },

  send: async (command) => {
    if (command.type === "stop") cancelAutoplay();
    try {
      const { snapshot } = get();
      await backend.player(command);
      if (snapshot) rememberTrack(snapshot, command);
    } catch (e) {
      toast.error((e as Error).message);
    }
  },

  queueCommand: async (command) => {
    try {
      set({ queue: await backend.queue(command) });
    } catch (e) {
      toast.error((e as Error).message);
    }
  },

  enqueue: async (ids, next) => {
    try {
      const n = await backend.queueAdd(ids, next);
      toast.success(next ? tn(n, "{n} item will play next", "{n} items will play next") : tn(n, "{n} item added to the queue", "{n} items added to the queue"));
    } catch (e) {
      toast.error((e as Error).message);
    }
  },

  previous: async () => {
    const { snapshot, queue } = get();
    if ((snapshot?.position ?? 0) > 3 || !queue?.hasPrevious) await get().send({ type: "seek_to", seconds: 0 });
    else await get().queueCommand({ type: "previous" });
  },
}));

/** True while a file is loaded (playing or paused). */
export const isActive = (s: PlaybackSnapshot | null): s is PlaybackSnapshot => !!s && !s.idle && !!s.location;

function current(queue: QueueView | null) {
  return queue?.current != null ? queue.entries[queue.current]?.location : undefined;
}

function canAdvance(queue: QueueView | null, location: string) {
  return current(queue) === location && queue?.repeat === "off" && !queue.hasNext
    && useSettings.getState().settings?.playback.autoplay_stream_episodes !== false;
}

let pending: { from: string; to?: string; controller: AbortController } | null = null;

// This job holds only a source lookup and a cancellable read. It must not
// change the player, queue, visible "Next episode" state or viewing history.
let preload: {
  episode: EpisodeContext;
  controller: AbortController;
  lookup: Promise<Awaited<ReturnType<typeof resolveNextEpisode>> | undefined>;
} | null = null;

function cancelPreload() {
  preload?.controller.abort();
  preload = null;
}

function prepareNext(episode: EpisodeContext, queue: QueueView | null, s: PlaybackSnapshot) {
  const remaining = (s.duration ?? 0) - s.position;
  // mpv can report the final timestamp just before the separate EOF event.
  if (s.location === episode.location && s.duration && remaining <= 0) return;
  if (!s.duration || remaining > Math.min(90, s.duration * 0.2)
      || s.idle || s.paused || s.buffering || s.location !== episode.location
      || !useSettings.getState().settings?.playback.preload_stream_episodes
      || !canAdvance(queue, episode.location)) {
    cancelPreload();
    return;
  }
  // Give the current stream priority. A small remaining buffer is fine if
  // it already reaches the end of the episode.
  const reserve = preload?.episode === episode ? 8 : 15;
  if (!s.castDevice && s.cacheSeconds != null && s.cacheSeconds + 1 < Math.min(reserve, remaining)) {
    cancelPreload();
    return;
  }
  if (preload?.episode === episode) return;
  cancelPreload();
  const controller = new AbortController();
  const { signal } = controller;
  const lookup = resolveNextEpisode(episode, signal).catch(() => undefined);
  preload = { episode, controller, lookup };
  void lookup.then((next) => {
    const first = next?.choices[0];
    // Never initiate P2P on behalf of an HTTPS or Real-Debrid viewer.
    if (signal.aborted || preload?.controller !== controller || s.castDevice || !episode.torrent || episode.viaDebrid
        || !first?.torrent || first.viaDebrid) return;
    const key = parseStreamLocation(first.location);
    if (!key?.episode) return;
    return backend.preloadStreamTorrent({
      source: first.source, filename: first.filename, ...key.episode,
    }, signal);
  }).catch(() => { /* Normal playback retries at EOF. */ });
}

export function cancelAutoplay() {
  cancelPreload();
  pending?.controller.abort();
  pending = null;
  if (usePlayer.getState().upcoming) usePlayer.setState({ upcoming: null });
}

// Some backends return from open before mpv publishes its tracks.
function applySeriesTracks(location: string, start: number) {
  function ready({ snapshot: s, queue }: PlayerStore) {
    if (current(queue) !== location) return true;
    if (!s || s.location !== location || s.idle || !s.tracks.length || s.buffering) return false;
    if (!s.castDevice) {
      for (const command of seriesTracks(s, start)) {
        void backend.player(command).catch(() => { /* Keep the native default. */ });
      }
    }
    return true;
  }
  if (start > 0 || ready(usePlayer.getState())) return;
  const unsubscribe = usePlayer.subscribe((state) => {
    if (ready(state)) {
      clearTimeout(timeout);
      unsubscribe();
    }
  });
  const timeout = setTimeout(unsubscribe, 30_000);
}

/** All episode starts, including those from saved sources, arm the same end handler. */
export async function playCatalogueStream(selection: Selection, signal: AbortSignal, previous?: string, startPaused = false) {
  if (pending?.controller.signal !== signal) cancelAutoplay();
  const result = await openCatalogueStream(selection, signal, previous, startPaused);
  if (!result) return;
  await usePlayer.getState().refresh();
  const { location, baseUrl, meta, year, quality, kind, filename, container, codecs, viaDebrid, stremio, addonId } = selection;
  if (!signal.aborted && current(usePlayer.getState().queue) === location) {
    if (parseStreamLocation(location)?.episode) applySeriesTracks(location, result.start);
    usePlayer.setState({
      episode: parseStreamLocation(location)?.episode
        ? { location, baseUrl, meta, year, quality, kind, filename, container, codecs, viaDebrid, stremio, addonId, torrent: selection.torrent }
        : null,
      upcoming: null,
    });
  }
  return result;
}

// Wait for mpv to identify the new file before handing it to the same receiver.
// Failed handoff must never make the next source open over the playing file.
async function continueCast(cast: CastTarget, location: string, signal: AbortSignal) {
  const { address, name, quality } = cast;
  for (let attempt = 0; attempt < 100; attempt++) {
    if (signal.aborted || current(usePlayer.getState().queue) !== location) return;
    const s = usePlayer.getState().snapshot;
    if (s?.location === location && !s.idle && s.hasVideo && !s.buffering) {
      if (!s.castDevice) await backend.castStart({ address, name }, location, quality, true);
      return;
    }
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
  throw new Error(t("Could not resume casting."));
}

async function advance(episode: EpisodeContext, cast?: CastTarget) {
  const prepared = preload?.episode === episode ? preload : null;
  if (prepared) preload = null;
  cancelAutoplay();
  const controller = prepared?.controller ?? new AbortController();
  const { signal } = controller;
  pending = { from: episode.location, controller };
  usePlayer.setState({ upcoming: {} });
  try {
    const ready = prepared ? await prepared.lookup : undefined;
    if (signal.aborted) return;
    const next = ready === undefined || ready?.choices.length === 0
      ? await resolveNextEpisode(episode, signal) : ready;
    if (!next || signal.aborted) return;
    const { title, location, choices } = next;
    if (pending?.controller === controller) pending.to = location;
    usePlayer.setState({ upcoming: { title, location } });
    // Limit automatic attempts: a dead magnet can take a long time to resolve.
    for (const choice of choices.slice(0, episode.viaDebrid ? 1 : 3)) {
      if (signal.aborted || !canAdvance(usePlayer.getState().queue, episode.location)) return;
      try {
        if (await playCatalogueStream(choice, signal, undefined, !!cast)) {
          if (cast) await continueCast(cast, location, signal).catch(() => toast.error(t("Could not resume casting.")));
          return;
        }
      } catch {
        // Try the next closest source for this very same episode.
      }
    }
    if (!signal.aborted) usePlayer.setState({ upcoming: { title, location, failed: true } });
  } catch {
    if (!signal.aborted) toast.error(t("Could not load the next episode."));
  } finally {
    prepared?.controller.abort();
    if (pending?.controller === controller) {
      pending = null;
      if (!usePlayer.getState().upcoming?.failed) usePlayer.setState({ upcoming: null });
    }
  }
}
