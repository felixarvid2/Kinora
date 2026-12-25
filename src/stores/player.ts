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
      on<PlaybackSnapshot>(PLAYER_STATE_EVENT, (snapshot) => set({ snapshot, error: null })),
      on<{ location: string; message: string }>(PLAYER_ERROR_EVENT, (e) => {
        const title = parseStreamLocation(e.location) && get().queue?.entries.find((entry) => entry.location === e.location)?.title;
        const name = title ?? e.location.split(/[\\/]/).pop() ?? e.location;
        const message = e.message.startsWith("rd_") ? debridError(new Error(e.message)) : e.message;
        toast.error(t("Could not play {name}: {message}", { name, message }));
      }),
      on<{ reason: string; location: string }>(PLAYER_ENDED_EVENT, ({ reason, location }) => {
        const { episode, queue } = get();
        if (!episode || episode.location !== location) return;
        // Consume once, even if the player sends another end notification.
        set({ episode: null });
        if (reason === "eof" && canAdvance(queue, location)) void advance(episode);
      }),
      on<QueueView>(QUEUE_EVENT, (queue) => {
        const { episode, upcoming } = get();
        const openingNext = upcoming?.location && current(queue) === upcoming.location;
        if (pending && !openingNext && !canAdvance(queue, pending.from)) cancelAutoplay();
        if (upcoming?.failed && current(queue) !== current(get().queue)) cancelAutoplay();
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
      await backend.player(command);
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

let pending: { from: string; controller: AbortController } | null = null;

export function cancelAutoplay() {
  pending?.controller.abort();
  pending = null;
  if (usePlayer.getState().upcoming) usePlayer.setState({ upcoming: null });
}

/** All episode starts, including those from saved sources, arm the same end handler. */
export async function playCatalogueStream(selection: Selection, signal: AbortSignal, previous?: string) {
  if (pending?.controller.signal !== signal) cancelAutoplay();
  const result = await openCatalogueStream(selection, signal, previous);
  if (!result) return;
  await usePlayer.getState().refresh();
  const { location, baseUrl, meta, year, quality, kind, filename, container, codecs, viaDebrid } = selection;
  if (current(usePlayer.getState().queue) === location) {
    usePlayer.setState({
      episode: parseStreamLocation(location)?.episode
        ? { location, baseUrl, meta, year, quality, kind, filename, container, codecs, viaDebrid }
        : null,
      upcoming: null,
    });
  }
  return result;
}

async function advance(episode: EpisodeContext) {
  cancelAutoplay();
  const controller = new AbortController();
  const { signal } = controller;
  pending = { from: episode.location, controller };
  usePlayer.setState({ upcoming: {} });
  try {
    const next = await resolveNextEpisode(episode, signal);
    if (!next || signal.aborted) return;
    const { title, location, choices } = next;
    usePlayer.setState({ upcoming: { title, location } });
    // Limit automatic attempts: a dead magnet can take a long time to resolve.
    for (const choice of choices.slice(0, episode.viaDebrid ? 1 : 3)) {
      if (signal.aborted || !canAdvance(usePlayer.getState().queue, episode.location)) return;
      try {
        if (await playCatalogueStream(choice, signal)) return;
      } catch {
        // Try the next closest source for this very same episode.
      }
    }
    if (!signal.aborted) usePlayer.setState({ upcoming: { title, location, failed: true } });
  } catch {
    if (!signal.aborted) toast.error(t("Could not load the next episode."));
  } finally {
    if (pending?.controller === controller) {
      pending = null;
      if (!usePlayer.getState().upcoming?.failed) usePlayer.setState({ upcoming: null });
    }
  }
}
