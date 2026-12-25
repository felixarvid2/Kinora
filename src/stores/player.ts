import { create } from "zustand";
import type { PlaybackSnapshot, PlayerCommand, QueueCommand, QueueView } from "@/types/api";
import { backend, on, PLAYER_ENDED_EVENT, PLAYER_ERROR_EVENT, PLAYER_STATE_EVENT, QUEUE_EVENT } from "@/services/backend";
import { parseStreamLocation } from "@/services/streamResume";
import { toast } from "./toasts";
import { t, tn } from "@/i18n";

interface PlayerStore {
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
        toast.error(t("Could not play {name}: {message}", { name, message: e.message }));
      }),
      on(PLAYER_ENDED_EVENT, () => undefined),
      on<QueueView>(QUEUE_EVENT, (queue) => set({ queue })),
    ]);
    return () => offs.forEach((off) => off());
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
