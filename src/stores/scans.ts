import { create } from "zustand";
import type { ScanEvent, ScanReport } from "@/types/api";
import { backend, LIBRARY_CHANGED_EVENT, on, SCAN_EVENT } from "@/services/backend";
import { toast } from "./toasts";
import { t, tn } from "@/i18n";
import { useLibraries } from "./libraries";

export interface ScanProgress {
  done: number;
  total: number;
  current: string;
}

interface ScanStore {
  /** Library id → progress (an entry exists while a scan runs). */
  running: Record<number, ScanProgress>;
  lastReport: Record<number, ScanReport>;
  /** Bumped whenever library contents change, so views can reload. */
  revision: number;
  connect: () => Promise<() => void>;
  scan: (libraryId: number) => Promise<void>;
  cancel: (libraryId: number) => Promise<void>;
}

export function summarise(r: ScanReport): string {
  const parts = [
    r.added && t("{n} added", { n: r.added }),
    r.updated && t("{n} updated", { n: r.updated }),
    r.missing && t("{n} missing", { n: r.missing }),
    r.restored && t("{n} restored", { n: r.restored }),
    r.nfoFiles && tn(r.nfoFiles, "{n} NFO file read", "{n} NFO files read"),
    r.skipped.length && tn(r.skipped.length, "{n} path skipped", "{n} paths skipped"),
    r.errors.length && t("{n} unreadable", { n: r.errors.length }),
  ].filter(Boolean);
  return parts.length ? parts.join(", ") : t("No changes");
}

export const useScans = create<ScanStore>((set, get) => ({
  running: {},
  lastReport: {},
  revision: 0,
  connect: async () => {
    const ids = await backend.runningScans().catch(() => [] as number[]);
    set({ running: Object.fromEntries(ids.map((id) => [id, { done: 0, total: 0, current: "" }])) });
    const offs = await Promise.all([
      on<ScanEvent>(SCAN_EVENT, (e) => {
        const running = { ...get().running };
        if (e.type === "started") running[e.libraryId] = { done: 0, total: 0, current: "" };
        else if (e.type === "progress") running[e.libraryId] = { done: e.done, total: e.total, current: e.current };
        else if (e.type === "finished") {
          delete running[e.report.libraryId];
          set({ lastReport: { ...get().lastReport, [e.report.libraryId]: e.report } });
          if (e.report.cancelled) toast.info(t("Scan cancelled"));
        } else {
          delete running[e.libraryId];
          toast.error(t("Scan failed: {message}", { message: e.message }));
        }
        set({ running });
      }),
      on<number>(LIBRARY_CHANGED_EVENT, () => {
        set({ revision: get().revision + 1 });
        // Libraries can change outside this window (folder watcher, another client).
        void useLibraries.getState().refresh();
      }),
    ]);
    return () => offs.forEach((off) => off());
  },
  scan: async (libraryId) => {
    try {
      await backend.scanLibrary(libraryId);
    } catch (e) {
      toast.error((e as Error).message);
    }
  },
  cancel: async (libraryId) => {
    await backend.cancelScan(libraryId).catch(() => undefined);
  },
}));
