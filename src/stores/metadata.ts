import { create } from "zustand";
import type { MatchReport, MetadataEvent } from "@/types/api";
import { backend, METADATA_EVENT, on } from "@/services/backend";
import { toast } from "./toasts";
import { t } from "@/i18n";

export interface MatchProgress {
  done: number;
  total: number;
  current: string;
}

interface MetadataStore {
  /** Library id → progress (an entry exists while matching runs). */
  running: Record<number, MatchProgress>;
  lastReport: Record<number, MatchReport>;
  connect: () => Promise<() => void>;
  match: (libraryId: number, retry?: boolean) => Promise<void>;
  cancel: (libraryId: number) => Promise<void>;
}

export function summariseMatch(r: MatchReport): string {
  const parts = [
    r.matched && t("{n} matched", { n: r.matched }),
    r.noMatch && t("{n} without a match", { n: r.noMatch }),
    r.skipped && t("{n} skipped", { n: r.skipped }),
    r.errors.length && t("{n} failed", { n: r.errors.length }),
  ].filter(Boolean);
  return parts.length ? parts.join(", ") : t("Nothing to match");
}

export const useMetadata = create<MetadataStore>((set, get) => ({
  running: {},
  lastReport: {},
  connect: async () => {
    const ids = await backend.runningMatches().catch(() => [] as number[]);
    set({ running: Object.fromEntries(ids.map((id) => [id, { done: 0, total: 0, current: "" }])) });
    const off = await on<MetadataEvent>(METADATA_EVENT, (e) => {
      const running = { ...get().running };
      if (e.type === "progress") {
        running[e.libraryId] = { done: e.done, total: e.total, current: e.current };
      } else if (e.type === "finished") {
        delete running[e.libraryId];
        set({ lastReport: { ...get().lastReport, [e.libraryId]: e.report } });
        // Background runs only speak up when something needs attention.
        if (e.report.stopped) toast.error(t("Metadata lookup stopped: {reason}", { reason: e.report.stopped }));
      } else {
        delete running[e.libraryId];
        toast.error(t("Metadata lookup failed: {message}", { message: e.message }));
      }
      set({ running });
    });
    return off;
  },
  match: async (libraryId, retry = false) => {
    try {
      set({ running: { ...get().running, [libraryId]: { done: 0, total: 0, current: "" } } });
      await backend.matchLibrary(libraryId, retry);
    } catch (e) {
      const running = { ...get().running };
      delete running[libraryId];
      set({ running });
      toast.error((e as Error).message);
    }
  },
  cancel: async (libraryId) => {
    await backend.cancelMatching(libraryId).catch(() => undefined);
  },
}));
