import { create } from "zustand";
import type { PlaybackSnapshot, PlayerCommand } from "@/types/api";
import { backend, on, PLAYER_ENDED_EVENT, PLAYER_ERROR_EVENT, PLAYER_STATE_EVENT } from "@/services/backend";
import { toast } from "./toasts";

interface PlayerStore {
  snapshot: PlaybackSnapshot | null;
  /** Start listening to backend player events. Returns a cleanup function. */
  connect: () => Promise<() => void>;
  open: (location: string, resume?: boolean) => Promise<boolean>;
  /** Play a library item (its best file). */
  playItem: (id: number, resume?: boolean) => Promise<boolean>;
  send: (command: PlayerCommand) => Promise<void>;
}

export const usePlayer = create<PlayerStore>((set) => ({
  snapshot: null,

  connect: async () => {
    const initial = await backend.playerState().catch(() => null);
    set({ snapshot: initial });
    const offs = await Promise.all([
      on<PlaybackSnapshot>(PLAYER_STATE_EVENT, (snapshot) => set({ snapshot })),
      on<{ location: string; message: string }>(PLAYER_ERROR_EVENT, (e) =>
        toast.error(`Could not play ${e.location.split(/[\\/]/).pop()}: ${e.message}`),
      ),
      on(PLAYER_ENDED_EVENT, () => undefined),
    ]);
    return () => offs.forEach((off) => off());
  },

  open: async (location, resume = true) => {
    try {
      const result = await backend.playerOpen(location, resume);
      if (result.start > 1) toast.info(`Resuming at ${Math.floor(result.start / 60)}:${String(Math.floor(result.start % 60)).padStart(2, "0")}`);
      return true;
    } catch (e) {
      toast.error((e as Error).message);
      return false;
    }
  },

  playItem: async (id, resume = true) => {
    try {
      const result = await backend.playItem(id, resume);
      if (result.start > 1) toast.info(`Resuming at ${Math.floor(result.start / 60)}:${String(Math.floor(result.start % 60)).padStart(2, "0")}`);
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
}));

/** True while a file is loaded (playing or paused). */
export const isActive = (s: PlaybackSnapshot | null): s is PlaybackSnapshot => !!s && !s.idle && !!s.location;
