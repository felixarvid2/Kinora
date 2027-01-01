import type { RemoteServer } from "@/types/api";
import { automaticSources } from "./automaticSource";
import { backend } from "./backend";
import { episodeCode, parseAddonMeta, parseAddonStreams, type AddonStream } from "./openStreams";
import { playPreferences } from "./playPreferences";
import { replaySelection, type Selection } from "./savedStreams";
import { localLocation, type Media } from "./screenTransfer";
import { addonSources } from "./stremio";
import { loadStreamPlugin } from "./streamPlugin";
import { parseStreamLocation } from "./streamResume";
import { playCatalogueStream } from "@/stores/player";

export async function screenTitle(server: RemoteServer, media: Media) {
  const location = localLocation(server, media);
  if (media.item) return (await backend.remoteItem(server.id, media.item)).title;
  const key = parseStreamLocation(location)!;
  const root = location.replace(/\/\d+\/\d+$/, "");
  const activity = await backend.streamActivity();
  const title = activity.catalogue.find(item => item.location === root)?.title ?? key.itemId;
  return key.episode ? title + " · " + episodeCode(key.episode.season, key.episode.episode) : title;
}

// Resolve only through this profile's providers. Never start a new peer session
// or queue a cloud transfer in response to a remote request.
async function freshSource(location: string, title: string, media: Media, signal: AbortSignal): Promise<Selection | undefined> {
  const { itemId, episode } = parseStreamLocation(location)!;
  const type = episode ? "series" : "movie";
  const imdbVideo = itemId.startsWith("tt") ? itemId + (episode ? ":" + episode.season + ":" + episode.episode : "") : undefined;
  const choose = (streams: AddonStream[]) => {
    const best = automaticSources(streams.filter(s => !s.stremio || s.stremio.cached), {
      episode: episode ?? null, imdbVideo, cached: () => false, audio: media.audio?.language, keepAudio: true,
      subtitles: media.subtitle?.language,
    }, playPreferences())[0]?.stream;
    if (best) return { ...best, location, title, source: best.url, year: null, images: [], torrent: false, automatic: true };
  };
  if (imdbVideo) {
    const addons = (await backend.stremioList()).filter(a => a.types.includes(type));
    const results = await Promise.all(addons.map(a => addonSources(a, imdbVideo, false, signal).catch(() => [])));
    signal.throwIfAborted();
    const source = choose(results.flat());
    if (source) return source;
  }
  const plugin = await loadStreamPlugin();
  if (!plugin) return;
  const { api } = plugin;
  const manifest = api.manifest();
  if (!manifest || typeof manifest !== "object" || !("id" in manifest) || manifest.id !== "org.kinora.open-streams") return;
  let id = itemId;
  if (episode) {
    const meta = parseAddonMeta(await api.meta(type, itemId), type);
    const video = meta.videos?.find(v => v.season === episode.season && v.episode === episode.episode);
    if (!video) return;
    id = video.id;
  }
  signal.throwIfAborted();
  return choose(parseAddonStreams(await api.streams(type, id)).streams);
}

export async function openScreen(server: RemoteServer, title: string, location: string, media: Media, signal: AbortSignal) {
  const check = () => {
    signal.throwIfAborted();
    if (window.__KINORA_LOCKED__ || document.hidden || localLocation(server, media) !== location) throw new Error("changed");
  };
  check();
  if (media.item) {
    await backend.playRemote(server.id, [media.item], 0, [title], true);
    return;
  }
  const download = (await backend.downloads()).find(d => d.streamLocation === location && d.status === "done");
  check();
  if (download) {
    await backend.playDownload(download.id, true);
    return;
  }
  const versions = await backend.catalogueVersions(location);
  const local = versions.find(v => v.durationMs && Math.abs(v.durationMs - media.durationMs) < 30000);
  check();
  if (local) {
    await backend.playCatalogueVersion(location, local.fileId, title, true);
    return;
  }
  const replay = await replaySelection(location, await backend.streamReplay(location), title);
  check();
  const selection = replay && !replay.torrent && (!replay.stremio || replay.stremio.cached)
    ? { ...replay, automatic: true } : await freshSource(location, title, media, signal);
  check();
  if (!selection || !await playCatalogueStream(selection, signal, undefined, true)) throw new Error("source");
}
