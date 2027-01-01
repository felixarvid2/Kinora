import { useEffect } from "react";
import { rememberCopy } from "./discover";
import { profileKey } from "@/lib/profile";
import { backend, inTauri } from "./backend";
import { saveOfflineTracks, offlineTracks } from "./offlineEpisodes";
import { audioRole, compatibleTrackLanguage } from "./episodeAudio";
import { choice, type TrackPreferences } from "./seriesTracks";
import { parseStreamLocation } from "./streamResume";
import { nextEpisode, resolveNextEpisode } from "./streamEpisodes";
import { PLUGIN_ADDON_URL, parseAddonMeta, type AddonMeta } from "./openStreams";
import { loadStreamPlugin } from "./streamPlugin";
import { canDownload, permanentSource, type Selection } from "./savedStreams";
import { languageRank, safeEpisodeFile } from "./sourceOrder";
import { useSyncStatus } from "./catalogueSync";
import type { Download } from "@/types/api";

export type Plan = {
  location: string; title: string; count: number; kind: "direct" | "torrent";
  quality: string; estimate?: number; tracks: TrackPreferences;
  targets?: string[];
};
const key = profileKey("kinora.travel.v1");
export const seriesOf = (location: string) => location.replace(/\/\d+\/\d+$/, "");
const jobs = new Map<string, AbortController>();

export function plans(): Plan[] {
  try {
    const saved: Plan[] = JSON.parse(localStorage.getItem(key) || "[]");
    return saved.filter(p => parseStreamLocation(p.location)?.provider === "org.kinora.open-streams"
      && Number.isInteger(p.count) && p.count > 0 && p.count <= 5 && !!p.tracks);
  } catch { return []; }
}

export function changePlan(location: string, plan?: Plan) {
  const root = seriesOf(location);
  jobs.get(root)?.abort();
  jobs.delete(root);
  const next = plans().filter(p => seriesOf(p.location) !== root);
  if (plan) next.push(plan);
  localStorage.setItem(key, JSON.stringify(next));
}

function durable(s: Selection, plan: Plan) {
  if (s.kind !== plan.kind || s.viaDebrid || s.addonId || s.stremio ||
    !canDownload(s.kind, s.source) || languageRank(s, plan.tracks.audio?.language) < 0) return;
  if (s.source.startsWith("magnet:?")) {
    // Drop trackers and display names. Never persist a private tracker token.
    const hash = new URL(s.source).searchParams.get("xt");
    return hash && /^urn:btih:[a-f0-9]{40}$/i.test(hash) ? "magnet:?xt=" + hash : undefined;
  }
  return permanentSource({kind:s.kind, url:s.source}, s.torrent);
}

export async function refill(plan: Plan, known?: AddonMeta) {
  const root = seriesOf(plan.location);
  const start = parseStreamLocation(plan.location);
  if (start?.provider !== "org.kinora.open-streams" || !start.episode || jobs.has(root)
    || window.__KINORA_LOCKED__ || !navigator.onLine || document.hidden) return 0;
  const controller = new AbortController();
  const { signal } = controller;
  jobs.set(root, controller);
  try {
    const [copies, progress] = await Promise.all([backend.downloads(), backend.streamProgress(root)]);
    const watched = new Set(progress.filter(p => p.watched).map(p => p.location));
    const conflict = () => useSyncStatus.getState().conflicts.some(c => seriesOf(c.local.location) === root);
    if (conflict()) return 0;
    let meta = known;
    if (!meta) {
      const plugin = await loadStreamPlugin();
      const manifest = plugin?.api.manifest();
      if (!plugin || !manifest || typeof manifest !== "object" || !("id" in manifest) || manifest.id !== start.provider) return 0;
      meta = parseAddonMeta(await plugin.api.meta("series", start.itemId), "series");
    }
    if (meta.id !== start.itemId) return 0;
    const videos = meta.videos ?? [];
    let cursor = start.episode;
    let prior = plan.location;
    let added = 0;
    const targets = [];
    while (targets.length < plan.count) {
      signal.throwIfAborted();
      const episode = nextEpisode(videos, cursor);
      if (!episode) break;
      cursor = episode;
      const location = root + "/" + episode.season + "/" + episode.episode;
      const previous = prior;
      prior = location;
      if (watched.has(location)) continue;
      targets.push({location,previous,episode});
    }
    signal.throwIfAborted();
    const saved = plans();
    const entry = saved.find(p => p.location === plan.location);
    if (entry) {
      entry.targets = targets.map(t => t.location);
      localStorage.setItem(key,JSON.stringify(saved));
    }
    for (const {location,previous,episode} of targets) {
      signal.throwIfAborted();
      if (conflict() || window.__KINORA_LOCKED__) break;
      const existing = copies.find(c => c.streamLocation === location);
      if (existing) {
        if (existing.travel) saveOfflineTracks(existing.id, location, plan.tracks);
        continue;
      }
      const result = await resolveNextEpisode({
        location: previous, kind: plan.kind, quality: plan.quality, filename: "", year: null,
        torrent: plan.kind === "torrent", baseUrl: PLUGIN_ADDON_URL, meta, audioLanguage: plan.tracks.audio?.language,
      }, signal);
      if (!result || result.location !== location) continue;
      const file = result.choices.find(s => s.location === location && safeEpisodeFile(s.filename, s.source, s.title, episode) && durable(s, plan));
      const source = file && durable(file, plan);
      if (!file || !source) continue;
      if (conflict() || window.__KINORA_LOCKED__) break;
      signal.throwIfAborted();
      const copy = await backend.downloadStream({location, source, title:result.title, filename:file.filename,
        kind:file.kind, quality:file.quality, year:null, poster:null}, source, true);
      saveOfflineTracks(copy.id, location, plan.tracks);
      added++;
    }
    return added;
  } finally {
    if (jobs.get(root) === controller) {
      jobs.delete(root);
      window.dispatchEvent(new Event("kinora:travel-updated"));
    }
  }
}

let refreshing: Promise<void> | undefined;
export function refreshPlans() {
  return refreshing ??= (async () => {
    for (const plan of plans()) {
      if (plans().some(p => p.location === plan.location)) await refill(plan).catch(() => 0);
    }
  })().finally(() => { refreshing = undefined; });
}

export function useTravelQueue() {
  useEffect(() => {
    if (!inTauri()) return;
    const run = () => { void refreshPlans(); };
    run();
    const timer = setInterval(run, 300000);
    let queued: ReturnType<typeof setTimeout>;
    const online = () => {
      clearTimeout(queued);
      queued = setTimeout(run, 3000);
    };
    window.addEventListener("online", online);
    window.addEventListener("kinora:episode-ended", online);
    document.addEventListener("visibilitychange", run);
    return () => {
      clearTimeout(queued);
      clearInterval(timer);
      document.removeEventListener("visibilitychange", run);
      window.removeEventListener("online", online);
      window.removeEventListener("kinora:episode-ended", online);
      jobs.forEach(job => job.abort());
      jobs.clear();
    };
  }, []);
}

export type Inspection = {status:"ready"|"video"|"audio"|"text"; audio?:string; text?:string; runtime?:number};
export async function inspectCopy(copy: Download): Promise<Inspection> {
  const wanted = copy.streamLocation ? offlineTracks(copy.id, copy.streamLocation) : undefined;
  const s = await backend.travelCheck(copy.id, wanted?.audio?.language, wanted?.subtitle);
  if (!s?.hasVideo) {
    rememberCopy(copy,{offline:false});
    return {status:"video"};
  }
  const languages = (kind:"audio"|"subtitle") => s.tracks.filter(t => t.kind === kind && (kind !== "audio" || audioRole(t) === "main")).map(t => choice(t)?.language ?? null);
  rememberCopy(copy, {audio:languages("audio"),text:languages("subtitle"),ms:s.duration ? s.duration*1000 : null});
  const selected = (kind: "audio" | "subtitle", id: number | null) => {
    const track = s.tracks.find(t => t.kind === kind && t.id === id);
    return track && choice(track);
  };
  const audio = selected("audio", s.audioTrack);
  const text = selected("subtitle", s.subtitleTrack);
  const a = wanted?.audio, b = wanted?.subtitle;
  const status = a && (!audio || !compatibleTrackLanguage(audio.language, a.language)
      || (a.role && a.role !== audio.role) || (a.dubbed && !audio.dubbed)) ? "audio"
    : b && (!text || !compatibleTrackLanguage(text.language, b.language) || b.forced !== text.forced || b.sdh !== text.sdh)
      ? "text" : "ready";
  return {status, audio:audio?.language, text:text?.language, runtime:s.duration ?? undefined};
}
