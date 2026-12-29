import { useEffect } from "react";
import { create } from "zustand";
import { flushProfile, profileChanged } from "./profileQueue";
import { restoreProfileTracks } from "./seriesTracks";
import { useSettings } from "@/stores/settings";
import { backend, inTauri, on } from "./backend";
import { useScans } from "@/stores/scans";
import { profileKey } from "@/lib/profile";
import type { RemoteServer } from "@/types/api";

type Point = { mark?: number; location: string; updatedAt: number; positionMs: number; durationMs: number | null; completed: boolean };
export type Conflict = { local: Point; remote: Point };
export type Decision = { conflict: Conflict; keep_local: boolean };
export type SyncResult = { changed: number; conflicts: Conflict[] };
const key = profileKey("kinora.catalogueSync");
function identity(s: RemoteServer) {
  return JSON.stringify([s.id, s.url, s.username, s.createdAt]);
}
export const useSyncStatus = create<{ conflicts: Conflict[]; enabled: boolean; show: boolean }>(() =>
  ({ conflicts: [], enabled: !!localStorage.getItem(key), show: false }));
export function enabledFor(s: RemoteServer) {
  return localStorage.getItem(key) === identity(s);
}
const extraKey = profileKey("kinora.extendedProfile");
export function profileEnabled(s: RemoteServer) {
  return enabledFor(s) && localStorage.getItem(extraKey) === identity(s);
}
export function chooseProfile(s: RemoteServer, enabled: boolean) {
  if (enabled && enabledFor(s)) localStorage.setItem(extraKey, identity(s));
  else localStorage.removeItem(extraKey);
}
export function chooseSync(s: RemoteServer, enabled: boolean) {
  if (!enabled || !enabledFor(s)) localStorage.removeItem(extraKey);
  if (enabled) localStorage.setItem(key, identity(s));
  else localStorage.removeItem(key);
  useSyncStatus.setState({ enabled, conflicts: [], show: false });
}

// Queue a pause behind an older periodic exchange instead of dropping the
// checkpoint. Never replay a decision against a different login.
let tail: Promise<unknown> = Promise.resolve();
export function syncNow(decision?: Decision) {
  const account = localStorage.getItem(key);
  const request = tail.then(async () => {
    if (!account || account !== localStorage.getItem(key)) return;
    const server = (await backend.remoteServers()).find(s => identity(s) === account);
    if (!server || !enabledFor(server)) return;
    const extended = profileEnabled(server);
    if (extended) await flushProfile();
    if (!enabledFor(server) || extended !== profileEnabled(server)) return;
    const result = extended ? await backend.syncProfile(server.id, decision)
      : decision ? await backend.syncCatalogue(server.id, decision) : await backend.syncCatalogue(server.id);
    if (extended && profileEnabled(server)) {
      const entries = await backend.profileEntries();
      if (!profileEnabled(server)) return;
      restoreProfileTracks(entries);
      profileChanged();
      const prefs = entries.find(e => e.value.kind === "languages")?.value;
      if (prefs?.kind === "languages") {
        if (!useSettings.getState().settings) await useSettings.getState().load();
        const current = useSettings.getState().settings;
        if (current && (JSON.stringify(current.playback.audio_languages) !== JSON.stringify(prefs.audio)
            || JSON.stringify(current.subtitles.languages) !== JSON.stringify(prefs.subtitles)
            || current.subtitles.auto_select !== prefs.autoSelect)) {
          await useSettings.getState().update(s => {
            s.playback.audio_languages = prefs.audio;
            s.subtitles.languages = prefs.subtitles;
            s.subtitles.auto_select = prefs.autoSelect;
          });
        }
      }
    }
    if (!enabledFor(server)) return;
    if (result.changed) useScans.setState(s => ({revision: s.revision + 1}));
    const prev = useSyncStatus.getState();
    const fresh = result.conflicts.some(c => !prev.conflicts.some(old => old.local.location === c.local.location));
    useSyncStatus.setState({ conflicts: result.conflicts, show: result.conflicts.length > 0 && (prev.show || fresh || !!decision) });
    return result;
  });
  tail = request.catch(() => undefined);
  return request;
}

// An explicit screen switch owns the pause it requested. The caller
// checks the acknowledgement and performs a single foreground exchange.
const pending = new Set<string>();
export async function pauseForSync(location: string) {
  let signal!: () => void;
  const saved = new Promise<void>(resolve => { signal = resolve; });
  const off = await on<string>("player://paused-checkpoint", key => { if (key === location) signal(); });
  pending.add(location);
  let timedOut = false;
  const timer = setTimeout(() => { timedOut = true; signal(); }, 8000);
  try {
    await backend.player({ type: "pause" });
    await saved;
    const state = await backend.playerState();
    return !timedOut && !!state?.paused && state.location === location;
  } finally {
    pending.delete(location);
    off();
    clearTimeout(timer);
  }
}

export function useCatalogueSync() {
  useEffect(() => {
    if (!inTauri()) return;
    const run = () => { void syncNow().catch(() => { /* retry on the next interval */ }); };
    const off = on<string>("player://paused-checkpoint", key => {
      if (key.startsWith("kinora-stream://") && !pending.has(key)) run();
    });
    run();
    const timer = setInterval(run, 60000);
    window.addEventListener("online", run);
    window.addEventListener("focus", run);
    return () => {
      void off.then(stop => stop());
      clearInterval(timer);
      window.removeEventListener("online", run);
      window.removeEventListener("focus", run);
    };
  }, []);
}
