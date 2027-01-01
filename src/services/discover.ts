import { profileKey } from "@/lib/profile";
import { backend } from "./backend";
import { audioRole, sameAudioLanguage } from "./episodeAudio";
import { parseStreamLocation, parseStreamTitle } from "./streamResume";
import type { AddonStream } from "./openStreams";
import type { Download, FileDetail, ItemDetail, ItemQuery, ItemSummary, RemoteServer } from "@/types/api";

export const filters = ["spoken", "text", "short", "offline", "tv"] as const;
export type Filter = typeof filters[number];
export type Formats = Record<string, number | boolean> | null;
type Languages = (string | null)[];
type Facts = {
  audio?: Languages; text?: Languages; ms?: number | null;
  offline?: boolean; height?: number | null; video?: FileDetail["streams"][number]; sound?: Languages;
};
type Source =
  | { kind: "local"; item: number; file: number }
  | { kind: "server"; item: number; server: RemoteServer }
  | { kind: "download"; copy: Download }
  | { kind: "streams"; location: string };
export type Version = Facts & { key: string; title: string; source: Source; label?: string; year?: number | null; overview?: string | null; poster?: string | null };

function swedish(list?: Languages) {
  if (list?.some(l => l && sameAudioLanguage(l, "sv"))) return true;
  if (!list || list.some(l => !l || /^(und|unk|mul|unknown)$/i.test(l))) return;
  return false;
}

function tvMatch(v: Facts, formats: Formats) {
  const video = v.video;
  if (!formats || !video?.codec || !video.width || !video.height || !video.frameRate || !v.sound?.length) return;
  const mime = new Map([["h264","video/avc"],["hevc","video/hevc"],["av1","video/av01"],["vp9","video/x-vnd.on2.vp9"]]).get(video.codec);
  if (!mime || video.frameRate > 30 || (video.bitDepth ?? 8) > 10) return;
  if (video.hdr) {
    if (!/^(hdr10|pq|hlg)$/i.test(video.hdr)) return;
    if (!formats.ten_bit || !formats[video.hdr.toLowerCase() === "hlg" ? "hlg" : "pq"]) return false;
  }
  if (!v.sound.some(c => c && /^(aac|mp3|opus|vorbis|flac)$/i.test(c))) return;
  const max = Number(formats[mime] ?? 0);
  return video.width <= max * 16 / 9 && video.height <= max;
}

export function match(v: Facts, active: Filter[], formats: Formats) {
  const checks = active.map(f => {
    switch (f) {
      case "spoken": return swedish(v.audio);
      case "text": return swedish(v.text);
      case "short": return v.ms && v.ms > 0 ? v.ms < 45 * 60000 : undefined;
      case "offline": return v.offline;
      case "tv": return tvMatch(v, formats);
    }
  });
  return checks.includes(false) ? "no" : checks.includes(undefined) ? "unknown" : "yes";
}

export function grouped(versions: Version[], active: Filter[], formats: Formats) {
  const groups = new Map<string, { key:string; versions: Version[]; matched:boolean }>();
  for (const v of versions) {
    const verdict = match(v, active, formats);
    if (verdict === "no") continue;
    const group = groups.get(v.key) ?? {key:v.key, versions:[], matched:false};
    group.versions.push(v);
    group.matched ||= verdict === "yes";
    groups.set(v.key, group);
  }
  // A single OK on the first version must never choose a less certain
  // source just because it happened to respond before the matching one.
  for (const group of groups.values()) {
    if (!group.matched || group.versions.length < 2) continue;
    const rank = (v: Version) => Number(match(v, active, formats) !== "yes");
    group.versions.sort((a,b) => rank(a) - rank(b));
  }
  return [...groups.values()];
}

// Never join on a translated name, filename or approximate year.
export function streamKey(location: string, imdb?: string) {
  const item = parseStreamLocation(location);
  const id = imdb || item?.itemId;
  if (!id || !/^tt\d+$/.test(id)) return location;
  if (item?.episode) return ["episode",id,item.episode.season,item.episode.episode].join(":");
  return parseStreamTitle(location)?.type === "movie" ? "movie:" + id : location;
}

const cacheKey = profileKey("kinora.discover.tracks");
type Cached = { id: string; title: string; versions: (Facts & {label?:string})[] };
function cache(): Cached[] {
  try {
    const entries = JSON.parse(localStorage.getItem(cacheKey) || "[]");
    return Array.isArray(entries) ? entries : [];
  } catch { return []; }
}
function remember(entry: Cached) {
  try {
    localStorage.setItem(cacheKey, JSON.stringify([entry,...cache().filter(c => c.id !== entry.id)].slice(0,200)));
  } catch { /* Optional metadata cache. */ }
}
const copyId = (d: Download) => ["copy",d.id,d.createdAt,d.completedAt,d.receivedBytes].join(":");
export function rememberCopy(d: Download, facts: Facts) {
  remember({id:copyId(d), title:d.title, versions:[facts]});
}
export function rememberSources(location: string, title: string, streams: AddonStream[]) {
  if (!parseStreamLocation(location)) return;
  remember({id:location, title, versions:streams.slice(0,40).map(s => ({
    audio:s.audioLanguages?.length ? s.audioLanguages : undefined,
    text:s.subtitleLanguages?.length ? s.subtitleLanguages : undefined,
    label:[s.kind === "torrent" ? "BitTorrent" : "HTTPS", s.quality].filter(Boolean).join(" · "),
  }))});
}

export function fileFacts(file: FileDetail): Facts {
  const tracks = file.streams ?? [];
  const languages = (kind:string) => tracks.filter(t => t.kind === kind &&
    (kind !== "audio" || audioRole(t) === "main")).map(t => t.language);
  return {
    height:file.height, ms:file.durationMs, video:tracks.find(t => t.kind === "video"),
    sound:tracks.filter(t => t.kind === "audio").map(t => t.codec),
    audio:tracks.length ? languages("audio") : undefined,
    text:tracks.length || file.subtitles?.length ? [...languages("subtitle"), ...(file.subtitles ?? []).map(s => s.language)] : undefined,
  };
}

type Detail = ItemSummary & Partial<ItemDetail>;
function movieId(d: Detail) {
  return d.externalIds?.find(id => id.provider === "imdb" && /^tt\d+$/.test(id.externalId))?.externalId;
}
function versions(d: Detail, server?: RemoteServer, seriesId?:string): Version[] {
  const files = (d.files ?? []).filter(f => !f.missing);
  const title = [d.parentTitle, d.seasonNumber != null ? "S" + d.seasonNumber + "E" + d.episodeNumber : "", d.title].filter(Boolean).join(" · ");
  const imdb = movieId(d);
  const key = seriesId && d.seasonNumber != null && d.episodeNumber != null && !d.episodeNumberEnd
    ? ["episode",seriesId,d.seasonNumber,d.episodeNumber].join(":")
    : imdb && d.kind === "movie" ? "movie:" + imdb : (server?.id ?? "local") + ":" + d.id;
  const base = {key, title, year:d.year, overview:d.overview, poster:d.poster};
  if (server) {
    // The remote API plays the server's preferred file, then height and size.
    const file = files[0];
    const facts = file && server.streamMaxHeight == null ? fileFacts(file) : {};
    return [{...base,...facts, ms:facts.ms ?? d.runtimeMs,offline:false, source:{kind:"server",server,item:d.id}}];
  }
  return files.map(f => ({
    ...base,...fileFacts(f),ms:f.durationMs ?? d.runtimeMs, label:f.path.split(/[\\/]/).pop(),
    offline:/^(?:\/(?!\/)|[A-Za-z]:[\\/])/.test(f.path),
    source:{kind:"local", item:d.id,file:f.id},
  }));
}

export async function collect(q:string, limit:number, signal:AbortSignal, onLocal?:(rows:Version[]) => void) {
  const query: ItemQuery = {search:q || undefined,includeSeries:true,kinds:["movie","episode","video"],limit};
  let more = false, failed = false;
  let error: Error | undefined;
  async function library(server?:RemoteServer) {
    const items = server ? (await backend.remoteItems(server.id,query)).items : await backend.listItems(query);
    if (items.length >= limit) more = true;
    const result: Version[][] = [];
    const shows = new Map<number,Promise<string|undefined>>();
    const detail = (id:number) => server ? backend.remoteItem(server.id,id) : backend.itemDetail(id);
    let cursor = 0;
    async function worker() {
      while (cursor < items.length && !signal.aborted) {
        const index = cursor++, item = items[index]!;
        if (item.missing) continue;
        try {
          const d = await detail(item.id);
          const show = d.kind === "episode" && d.ancestors?.find(a => a.kind === "show");
          if (show && !shows.has(show.id) && !signal.aborted) {
            shows.set(show.id, detail(show.id).then(movieId).catch(() => undefined));
          }
          result[index] = versions(d, server, show ? await shows.get(show.id) : undefined);
        } catch { failed = true; }
      }
    }
    await Promise.all([worker(),worker(),worker()]);
    return result.flat();
  }
  async function remote() {
    const servers = await backend.remoteServers();
    const rows:Version[] = [];
    for (const server of servers) {
      if (signal.aborted) break;
      try { rows.push(...await library(server)); } catch { failed = true; }
    }
    return rows;
  }
  const attempt = async <T>(p:Promise<T[]>): Promise<T[]> => p.catch(() => {failed = true; return [];});
  const pending = navigator.onLine ? attempt(remote()) : Promise.resolve([]);
  const [local, downloads, titles, saved, activity] = await Promise.all([
    library().catch((e:Error) => {error=e; return [];}), attempt(backend.downloads()),
    attempt(backend.streamTitles()), attempt(backend.savedStreams()),
    backend.streamActivity().catch(() => {failed = true; return {playback:[], catalogue:[]};}),
  ]);
  const rows = [...local];
  const known = new Map(cache().map(c => [c.id,c]));
  const includes = (title:string) => title.toLowerCase().includes(q.toLowerCase());
  for (const d of downloads) {
    if (d.status !== "done" || d.kind === "track" || !includes(d.title)) continue;
    const facts = known.get(copyId(d))?.versions[0];
    const key = d.streamLocation ? streamKey(d.streamLocation) : d.serverId + ":" + d.itemId;
    rows.push({key,title:d.title,poster:d.poster,source:{kind:"download",copy:d},offline:true,...facts});
  }
  const history = new Map(activity.playback.map(p => [p.location,p]));
  const links = new Map([...titles,...saved,...activity.catalogue].map(t => [t.location,t.title]));
  for (const [location, p] of history) if (p.title) links.set(location,p.title);
  for (const entry of known.values()) if (parseStreamLocation(entry.id)) links.set(entry.id,entry.title);
  for (const [location,title] of links) {
    if (!includes(title) || !(parseStreamLocation(location) || parseStreamTitle(location))) continue;
    const variants = known.get(location)?.versions;
    const distinct = new Set<string>();
    for (const facts of variants?.length ? variants : [{}]) {
      const signature = JSON.stringify(facts);
      if (distinct.has(signature)) continue;
      distinct.add(signature);
      rows.push({...facts,key:streamKey(location),title,source:{kind:"streams",location},offline:false,ms:history.get(location)?.durationMs});
    }
  }
  if (!signal.aborted) onLocal?.(rows);
  const servers = await pending;
  const byServer = new Map(servers.map(v => [v.source.kind === "server" ? v.source.server.id + ":" + v.source.item : "",v.key]));
  const combined = rows.map(v => v.source.kind === "download" ? {...v,key:byServer.get(v.key) ?? v.key} : v);
  return {rows:[...combined,...servers],more,failed,...(error && {error})};
}
