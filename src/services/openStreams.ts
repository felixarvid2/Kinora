import { profileKey } from "@/lib/profile";
import { releaseDate } from "./episodeDates";
// Client for the Stremio-protocol add-on that powers the Streams page.
//
// The add-on is a small local HTTP server (plugins/open-streams in
// kinora-plugins). It speaks the Stremio add-on protocol: a manifest, catalog,
// meta and stream resources. This client only talks to loopback addresses, so
// the page cannot be pointed at an arbitrary host.

export const DEFAULT_ADDON_URL = "http://127.0.0.1:8787";
export const ADDON_URL_KEY = profileKey("kinora.openStreams.addonUrl");
/** Virtual base address used when a stream-provider plugin runs inside Kinora. */
export const PLUGIN_ADDON_URL = "http://open-streams.plugin";

type VirtualAddon = (path: string, init?: { method?: string; body?: unknown }) => Promise<{ status: number; body: unknown }>;
let virtualAddon: VirtualAddon | null = null;

/** Route the add-on client to an in-process plugin instead of HTTP. */
export function setVirtualAddon(handler: VirtualAddon | null) {
  virtualAddon = handler;
}

export interface CatalogExtra {
  name: string;
  isRequired?: boolean;
  options?: string[];
}

export interface AddonCatalog {
  type: string;
  id: string;
  name: string;
  extra?: CatalogExtra[];
}

export interface AddonManifest {
  id: string;
  version: string;
  name: string;
  description?: string;
  resources: Array<string | { name: string; types?: string[]; idPrefixes?: string[] }>;
  types: string[];
  catalogs: AddonCatalog[];
  idPrefixes?: string[];
}

export interface CatalogMeta {
  audioLanguages?: string[];
  imdbId?: string;
  id: string;
  type: string;
  name: string;
  poster?: string;
  background?: string;
  description?: string;
  releaseInfo?: string;
}

export interface CatalogResponse {
  metas: CatalogMeta[];
}

export interface SeriesVideo {
  id: string;
  title: string;
  season: number;
  episode: number;
  overview?: string;
  thumbnail?: string;
  released?: string;
}

export interface AddonMeta {
  imdbId?: string;
  id: string;
  type: string;
  name: string;
  poster?: string;
  background?: string;
  description?: string;
  releaseInfo?: string;
  credits?: string;
  externalUrl?: string;
  videos?: SeriesVideo[];
  "x-kinora"?: {
    licenseUrl?: string;
    collections?: string[];
    archiveUrl?: string;
    sourceName?: string;
    pageUrl?: string;
  };
}

export type StreamKind = "torrent" | "direct";

export interface AddonStream {
  /** Metadata inspection verifies the selected filename, not its decodability. */
  inspectedFile?: boolean;
  reportedQuality?: boolean;
  reportedContainer?: boolean;
  audioLanguages?: string[];
  subtitleLanguages?: string[];
  stremio?: import("@/types/api").StremioReplay;
  addonId?: string;
  /** The playback URL, torrent URL or magnet link. */
  url: string;
  kind: StreamKind;
  quality: string;
  filename: string;
  size?: number;
  container: string;
  /** What the source is, in a word: "BitTorrent" or the URL's host. */
  sourceLabel: string;
  /** Add-ons sometimes give codec details only in the source label. */
  codecs?: string;
  name?: string;
  title?: string;
}

export interface StreamsResponse {
  streams: AddonStream[];
}

interface RawStream {
  url?: unknown;
  infoHash?: unknown;
  name?: unknown;
  title?: unknown;
  behaviorHints?: { filename?: unknown; videoSize?: unknown };
  "x-kinora"?: { kind?: unknown; quality?: unknown; filename?: unknown; size?: unknown; container?: unknown; videoCodec?: unknown; audioCodec?: unknown };
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

const PRIVATE_V4 = /^(?:10\.\d{1,3}\.\d{1,3}\.\d{1,3}|172\.(?:1[6-9]|2\d|3[01])\.\d{1,3}\.\d{1,3}|192\.168\.\d{1,3}\.\d{1,3}|100\.(?:6[4-9]|[7-9]\d|1[01]\d|12[0-7])\.\d{1,3}\.\d{1,3})$/;

function validPrivateIpv4(host: string): boolean {
  return PRIVATE_V4.test(host) && host.split(".").every((part) => Number(part) <= 255);
}

/** Whether the host is loopback, a private IPv4/LAN address, or a `.local` name. */
export function isLocalAddonHost(input: string): boolean {
  const host = input.toLowerCase().replace(/^\[|\]$/g, "");
  return (
    host === "127.0.0.1" ||
    host === "localhost" ||
    host === "::1" ||
    host.endsWith(".local") ||
    validPrivateIpv4(host)
  );
}

/**
 * Validate and tidy an add-on base URL. Loopback and private LAN addresses
 * over http are accepted (so a phone can reach an add-on running on a
 * computer); a pasted `/manifest.json` is stripped so either form works.
 */
export function normalizeAddonUrl(input: string): string {
  let raw = input.trim();
  if (!raw) throw new Error("Enter the add-on address.");
  if (raw === PLUGIN_ADDON_URL) return PLUGIN_ADDON_URL;
  if (!/^[a-z][a-z0-9+.-]*:\/\//i.test(raw)) raw = `http://${raw}`;
  let url: URL;
  try {
    url = new URL(raw);
  } catch {
    throw new Error(`“${input.trim()}” is not a valid address.`);
  }
  if (url.protocol !== "http:") {
    throw new Error("The add-on must run on this computer or local network over http:// (loopback or a private address).");
  }
  if (url.username || url.password) {
    throw new Error("The add-on address must not contain a user name or password.");
  }
  const host = url.hostname.toLowerCase();
  if (!isLocalAddonHost(host)) {
    throw new Error("The add-on must run on this computer or local network: use 127.0.0.1, localhost or a private LAN address.");
  }
  if (url.search || url.hash) {
    throw new Error("The add-on address must not have a query string or fragment.");
  }
  let path = url.pathname.replace(/\/+$/, "");
  if (path.endsWith("/manifest.json")) path = path.slice(0, -"/manifest.json".length);
  return `${url.protocol}//${url.host}${path}`;
}

export function storedAddonUrl(): string {
  try {
    return normalizeAddonUrl(localStorage.getItem(ADDON_URL_KEY) ?? DEFAULT_ADDON_URL);
  } catch {
    return DEFAULT_ADDON_URL;
  }
}

export function episodeCode(season: number, episode: number): string {
  return season > 0 ? `S${String(season).padStart(2, "0")}E${String(episode).padStart(2, "0")}` : `E${String(episode).padStart(2, "0")}`;
}

export function episodeOrder(a: Pick<SeriesVideo, "season" | "episode">, b: Pick<SeriesVideo, "season" | "episode">) {
  return Number(a.season === 0) - Number(b.season === 0) || a.season - b.season || a.episode - b.episode;
}

interface JsonRequest {
  method?: string;
  body?: unknown;
  signal?: AbortSignal;
}

async function requestJson(url: string, options: JsonRequest = {}): Promise<unknown> {
  const { method, body, signal } = options;
  if (virtualAddon && url.startsWith(PLUGIN_ADDON_URL)) {
    const path = url.slice(PLUGIN_ADDON_URL.length) || "/";
    if (signal?.aborted) throw new Error("The request was cancelled.");
    try {
      const answer = await virtualAddon(path, { method, body });
      if (answer.status < 200 || answer.status >= 300) {
        const detail =
          isRecord(answer.body) && typeof answer.body.error === "string" ? `: ${answer.body.error}` : "";
        throw new Error(`The add-on answered ${answer.status}${detail}.`);
      }
      return answer.body;
    } catch (e) {
      if (signal?.aborted) throw new Error("The request was cancelled.");
      if (e instanceof Error) throw e;
      throw new Error(String(e));
    }
  }
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 20_000);
  const abort = () => controller.abort();
  signal?.addEventListener("abort", abort, { once: true });
  const headers: Record<string, string> = { Accept: "application/json" };
  const init: RequestInit = { headers, signal: controller.signal };
  if (method) init.method = method;
  if (body !== undefined) {
    headers["Content-Type"] = "application/json";
    init.body = JSON.stringify(body);
  }
  let response: Response;
  try {
    response = await fetch(url, init);
  } catch (e) {
    if (signal?.aborted) throw new Error("The request was cancelled.");
    const reason = controller.signal.aborted ? "the add-on did not answer within 20 seconds" : "the add-on is not running or not reachable";
    throw new Error(`Could not reach the add-on at ${url}: ${reason}.`);
  } finally {
    clearTimeout(timer);
    signal?.removeEventListener("abort", abort);
  }
  if (!response.ok) {
    let detail = "";
    try {
      const body = (await response.json()) as { error?: unknown };
      if (typeof body.error === "string") detail = `: ${body.error}`;
    } catch {
      // Not JSON; the status is enough.
    }
    throw new Error(`The add-on answered ${response.status}${detail}.`);
  }
  try {
    return (await response.json()) as unknown;
  } catch {
    throw new Error("The add-on sent an answer that is not JSON.");
  }
}

/** Fetch and check `manifest.json`. */
export async function fetchAddonManifest(baseInput: string, signal?: AbortSignal): Promise<AddonManifest> {
  const base = normalizeAddonUrl(baseInput);
  const raw = await requestJson(`${base}/manifest.json`, { signal });
  if (!isRecord(raw) || typeof raw.id !== "string" || typeof raw.name !== "string" || typeof raw.version !== "string") {
    throw new Error("The answer is not a Stremio add-on manifest.");
  }
  const catalogs: AddonCatalog[] = [];
  if (Array.isArray(raw.catalogs)) {
    for (const c of raw.catalogs) {
      if (!isRecord(c) || typeof c.id !== "string" || typeof c.type !== "string" || typeof c.name !== "string") continue;
      catalogs.push({
        id: c.id,
        type: c.type,
        name: c.name,
        extra: Array.isArray(c.extra)
          ? c.extra
              .filter((e): e is Record<string, unknown> => isRecord(e) && typeof e.name === "string")
              .map((e) => ({
                name: e.name as string,
                isRequired: typeof e.isRequired === "boolean" ? e.isRequired : undefined,
                options: Array.isArray(e.options) ? e.options.filter((o): o is string => typeof o === "string") : undefined,
              }))
          : undefined,
      });
    }
  }
  return {
    id: raw.id,
    version: raw.version,
    name: raw.name,
    description: typeof raw.description === "string" ? raw.description : undefined,
    resources: Array.isArray(raw.resources)
      ? raw.resources.filter((r): r is string | { name: string; types?: string[]; idPrefixes?: string[] } => typeof r === "string" || (isRecord(r) && typeof r.name === "string"))
      : [],
    types: Array.isArray(raw.types) ? raw.types.filter((t): t is string => typeof t === "string") : [],
    catalogs,
  };
}

/**
 * The catalog for one tab of the Streams page. Open Streams names its
 * catalogs `movies-popular`, `movies-newest`, `series-popular` and
 * `series-newest`; for another add-on we fall back to its first (or second)
 * catalog of that type.
 */
export function pickCatalog(manifest: AddonManifest, type: "movie" | "series" = "movie", sort: "popular" | "newest" = "popular"): AddonCatalog | null {
  const catalogs = manifest.catalogs.filter((c) => c.type === type);
  if (catalogs.length === 0) return null;
  const wanted = `${type === "series" ? "series" : "movies"}-${sort}`;
  return (
    catalogs.find((c) => c.id === wanted) ??
    catalogs[Math.min(sort === "newest" ? 1 : 0, catalogs.length - 1)] ??
    null
  );
}

function catalogPath(catalog: AddonCatalog, search: string, skip: number, genre?: string): string {
  const extra: string[] = [];
  const text = search.trim();
  if (genre) extra.push(`genre=${encodeURIComponent(genre)}`);
  if (text) extra.push(`search=${encodeURIComponent(text)}`);
  if (skip > 0) extra.push(`skip=${skip}`);
  const suffix = extra.length ? `/${extra.join("&")}` : "";
  return `${encodeURIComponent(catalog.type)}/${encodeURIComponent(catalog.id)}${suffix}.json`;
}

/** Fetch one page of a catalog, optionally filtered by `search`. */
export async function fetchAddonCatalog(
  baseInput: string,
  catalog: AddonCatalog,
  options: { search?: string; skip?: number; genre?: string } = {},
  signal?: AbortSignal,
): Promise<CatalogResponse> {
  const base = normalizeAddonUrl(baseInput);
  const raw = await requestJson(`${base}/catalog/${catalogPath(catalog, options.search ?? "", options.skip ?? 0, options.genre)}`, { signal });
  if (!isRecord(raw) || !Array.isArray(raw.metas)) {
    throw new Error("The add-on sent a catalog without a list of films.");
  }
  return { metas: parseCatalogMetas(raw.metas, catalog.type) };
}

function imdbField(m: Record<string, unknown>) {
  const value = m.imdb_id ?? m.imdbId;
  return typeof value === "string" && /^tt\d{5,10}$/.test(value) ? value : undefined;
}

/** Fetch full metadata for one item. */
export async function fetchAddonMeta(baseInput: string, type: string, id: string, signal?: AbortSignal): Promise<AddonMeta> {
  const base = normalizeAddonUrl(baseInput);
  const raw = await requestJson(`${base}/meta/${encodeURIComponent(type)}/${encodeURIComponent(id)}.json`, { signal });
  return parseAddonMeta(raw, type);
}

export function parseAddonMeta(raw: unknown, type: string): AddonMeta {
  if (!isRecord(raw) || !isRecord(raw.meta) || typeof raw.meta.id !== "string" || typeof raw.meta.name !== "string") {
    throw new Error("The add-on sent metadata in an unexpected shape.");
  }
  const m = raw.meta as Record<string, unknown> & { id: string; name: string };
  const x = isRecord(m["x-kinora"]) ? m["x-kinora"] : undefined;
  const videos: SeriesVideo[] = Array.isArray(m.videos)
    ? m.videos.flatMap((v) => {
        if (!isRecord(v) || typeof v.id !== "string") return [];
        const season = Number(v.season ?? 0);
        const episode = Number(v.episode ?? v.number ?? 0);
        if (!Number.isFinite(season) || !Number.isFinite(episode)) return [];
        const title = typeof v.title === "string" ? v.title : typeof v.name === "string" ? v.name : `S${season}E${episode}`;
        return [{
          id: v.id, title, season, episode,
          thumbnail: typeof v.thumbnail === "string" ? v.thumbnail : undefined,
          released: releaseDate(v.released) ?? releaseDate(v.airDate) ?? releaseDate(v.firstAired),
          overview: typeof v.overview === "string" ? v.overview : undefined,
        }];
      })
    : [];
  return {
    id: m.id,
    imdbId: imdbField(m),
    type: typeof m.type === "string" ? m.type : type,
    name: m.name,
    poster: typeof m.poster === "string" ? m.poster : undefined,
    background: typeof m.background === "string" ? m.background : undefined,
    description: typeof m.description === "string" ? m.description : undefined,
    releaseInfo: typeof m.releaseInfo === "string" ? m.releaseInfo : undefined,
    credits: typeof m.credits === "string" ? m.credits : undefined,
    externalUrl: typeof m.externalUrl === "string" ? m.externalUrl : undefined,
    videos,
    "x-kinora": x
      ? {
          licenseUrl: typeof x.licenseUrl === "string" ? x.licenseUrl : undefined,
          collections: Array.isArray(x.collections) ? x.collections.filter((c): c is string => typeof c === "string") : undefined,
          archiveUrl: typeof x.archiveUrl === "string" ? x.archiveUrl : undefined,
          sourceName: typeof x.sourceName === "string" ? x.sourceName : undefined,
          pageUrl: typeof x.pageUrl === "string" ? x.pageUrl : undefined,
        }
      : undefined,
  };
}

export function qualityFromText(text: string): string {
  const match = text.match(/(?:^|[^0-9])(2160p|4K|1080p|720p|576p|480p|360p|240p)(?![0-9])/i);
  if (!match) return "";
  const q = match[1]!.toLowerCase();
  return q === "2160p" || q === "4k" ? "4K" : q;
}

export function containerFromName(name: string): string {
  const dot = name.lastIndexOf(".");
  return dot >= 0 ? name.slice(dot + 1).toLowerCase().slice(0, 8) : "";
}

function filenameFromUrl(url: string): string {
  try {
    const last = new URL(url).pathname.split("/").filter(Boolean).pop() ?? "";
    return decodeURIComponent(last);
  } catch {
    return "";
  }
}

export function torrentRequest(stream: AddonStream, episode: SeriesVideo | null) {
  return {
    source: stream.url,
    filename: stream.filename,
    ...(episode ? { season: episode.season, episode: episode.episode } : {}),
  };
}

export function withTorrentFile(stream: AddonStream, filename: string): AddonStream {
  return { ...stream, filename, container: containerFromName(filename), inspectedFile: true, reportedContainer: false };
}

// Kinora relays the original file (see Movie::mime in kinora-cast). A
// container alone cannot establish codec support on a particular receiver.
export function chromecastSupport(stream: AddonStream): "likely" | "unknown" | "unsupported" {
  const urlFile = stream.kind === "direct" ? filenameFromUrl(stream.url) : "";
  const formats = [stream.container, containerFromName(stream.filename), containerFromName(urlFile)]
    .map((s) => s.toLowerCase().replace(/^video\//, ""));
  if (formats.some((f) => /^(mkv|avi|m2?ts|ogv|mpg|mpeg|m3u8|mpd|wmv|flv|vob|ts)$/.test(f))) return "unsupported";

  // Favour older receivers too. HEVC, HDR and surround passthrough depend
  // on the Chromecast model and on what the connected TV can decode.
  const info = [stream.filename, stream.title, stream.name, stream.codecs, stream.quality, urlFile].join(" ").replaceAll("_", " ");
  const unsupportedVideo = /\b(?:[hx][. -]?265|hevc|hev1|hvc1|av0?1|xvid|divx|mpeg[. -]?2|hi10p|1[02][. -]?bit)\b/i;
  const advancedDisplay = /\b(?:hdr(?:10)?|dovi|dolby[. -]?vision|4k|2160p|4320p|uhd)\b/i;
  const unsupportedAudio = /\b(?:dts(?:[. -]?hd)?|truehd|atmos|e?[. -]?ac[. -]?3|ddp?|flac|pcm)(?![a-z])/i;
  if (unsupportedVideo.test(info) || advancedDisplay.test(info) || unsupportedAudio.test(info)) return "unsupported";

  const format = formats.find((f) => /^(mp4|m4v|mov|webm)$/.test(f));
  if (!format) return "unknown";
  const wrongCodec = format === "webm"
    ? /\b(?:[hx][. -]?264|avc1?|aac|mp3)\b/i
    : /\b(?:vp0?[89]|opus|vorbis|prores)\b/i;
  return wrongCodec.test(info) ? "unsupported" : "likely";
}

// Do not infer a dub from the title, translation, country or subtitle list.
function spokenLanguages(data: Record<string, unknown>) {
  const values = [data.audioLanguages, data.spokenLanguages, data.spoken_languages, data.audioLanguage]
    .flatMap(v => Array.isArray(v) ? v : [v])
    .map(v => isRecord(v) ? v.iso_639_1 ?? v.language : v)
    .filter((v): v is string => typeof v === "string")
    .flatMap(v => v.split(/[,;|/]/)).map(v => v.trim()).filter(v => v && v.length <= 48 && !/^(?:und|unk|unknown|mul|zxx)$/i.test(v));
  return values.length ? { audioLanguages: [...new Set(values)] } : {};
}

// Subtitle links may be short lived or contain tokens. Only keep declared
// language hints here, and never let them count as spoken languages.
function subtitleLanguages(data: Record<string, unknown>) {
  const values = [data.subtitleLanguages, data.subtitles]
    .flatMap(v => Array.isArray(v) ? v : [v])
    .map(v => isRecord(v) ? v.lang ?? v.language : v)
    .filter((v): v is string => typeof v === "string")
    .flatMap(v => v.split(/[,;|]/)).map(v => v.trim())
    .filter(v => /^[\p{L}][\p{L}\d _-]{1,47}$/u.test(v) && !/^(?:und|unk|unknown|mul|zxx)$/i.test(v));
  return values.length ? { subtitleLanguages: [...new Set(values)] } : {};
}

/** Turn raw Stremio stream objects into what the Streams page can play. */
export function parseStreams(rawStreams: unknown[]): StreamsResponse {
  const streams: AddonStream[] = [];
  for (const item of rawStreams) {
    if (!isRecord(item)) continue;
    const raw = item as RawStream;
    if (typeof raw.url !== "string" || !raw.url) continue;
    const magnet = raw.url.startsWith("magnet:?");
    const torrentUrl = /^https?:\/\//i.test(raw.url) && /\.torrent(?:[?#]|$)/i.test(raw.url);
    if (!magnet && !/^https?:\/\//i.test(raw.url)) continue;
    let parsedUrl: URL | null = null;
    if (!magnet) {
      try {
        parsedUrl = new URL(raw.url);
      } catch {
        continue;
      }
    }
    const hints = isRecord(raw.behaviorHints) ? raw.behaviorHints : undefined;
    const x = isRecord(raw["x-kinora"]) ? raw["x-kinora"] : undefined;
    const name = typeof raw.name === "string" ? raw.name : undefined;
    const title = typeof raw.title === "string" ? raw.title : undefined;
    const kind: StreamKind =
      x?.kind === "torrent" || x?.kind === "direct" ? x.kind : magnet || torrentUrl || typeof raw.infoHash === "string" ? "torrent" : "direct";
    const niceName = name?.split("\n")[0]?.trim() ?? "";
    const quality =
      typeof x?.quality === "string" && x.quality
        ? x.quality
        : qualityFromText(`${name ?? ""} ${title ?? ""}`) || (kind === "direct" ? "HTTPS" : "Torrent");
    const filename =
      (typeof x?.filename === "string" && x.filename) ||
      (typeof hints?.filename === "string" && hints.filename) ||
      (title?.split("\n")[0]?.trim() || "") ||
      filenameFromUrl(raw.url) ||
      "Stream";
    const sizeRaw = typeof x?.size === "number" ? x.size : typeof hints?.videoSize === "number" ? hints.videoSize : undefined;
    const size = sizeRaw && Number.isFinite(sizeRaw) && sizeRaw > 0 ? sizeRaw : undefined;
    const container =
      (typeof x?.container === "string" && x.container) || containerFromName(filename);
    const sourceLabel =
      kind === "torrent"
        ? "BitTorrent"
        : parsedUrl?.hostname === "archive.org"
          ? "HTTPS"
          : (parsedUrl?.hostname ?? "Kinora");
    streams.push({
      ...spokenLanguages({ ...hints, ...x, ...item }),
      ...subtitleLanguages({ ...hints, ...x, ...item }),
      url: raw.url,
      kind,
      ...(typeof x?.quality === "string" && x.quality ? { reportedQuality: true } : {}),
      ...(typeof x?.container === "string" && x.container ? { reportedContainer: true } : {}),
      quality,
      filename,
      size,
      container,
      sourceLabel,
      codecs: [name?.split("\n").slice(1).join(" "), x?.videoCodec, x?.audioCodec]
        .filter((v) => typeof v === "string" && v).join(" ") || undefined,
      name: niceName || undefined,
      title: title?.replace(/\n/g, " · "),
    });
  }
  return { streams };
}

/** Fetch the playable streams for an item. Streams without an HTTP(S) URL are left out. */
export async function fetchAddonStreams(baseInput: string, type: string, id: string, signal?: AbortSignal): Promise<StreamsResponse> {
  const base = normalizeAddonUrl(baseInput);
  const raw = await requestJson(`${base}/stream/${encodeURIComponent(type)}/${encodeURIComponent(id)}.json`, { signal });
  return parseAddonStreams(raw);
}

export function parseAddonStreams(raw: unknown): StreamsResponse {
  if (!isRecord(raw) || !Array.isArray(raw.streams)) {
    throw new Error("The add-on sent streams in an unexpected shape.");
  }
  return parseStreams(raw.streams);
}

/** A user-defined page the add-on scrapes, mirroring the add-on's JSON schema. */
export interface CustomSource {
  id: string;
  name: string;
  type: "movie";
  url: string;
  itemSelector?: string;
  titleSelector?: string;
  linkSelector?: string;
  posterSelector?: string;
  descriptionSelector?: string;
  yearSelector?: string;
  streamSelector?: string;
  streamAttribute?: string;
  streamRegex?: string;
}

export type CustomSourceInput = Omit<CustomSource, "id"> & { id?: string };

function optionalString(value: unknown): string | undefined {
  return typeof value === "string" && value.trim() ? value.trim() : undefined;
}

function parseCustomSource(raw: unknown): CustomSource {
  if (!isRecord(raw) || typeof raw.id !== "string" || typeof raw.name !== "string" || typeof raw.url !== "string") {
    throw new Error("The add-on sent a page recipe in an unexpected shape.");
  }
  const source: CustomSource = { id: raw.id, name: raw.name, type: "movie", url: raw.url };
  for (const key of [
    "itemSelector",
    "titleSelector",
    "linkSelector",
    "posterSelector",
    "descriptionSelector",
    "yearSelector",
    "streamSelector",
    "streamAttribute",
    "streamRegex",
  ] as const) {
    const value = optionalString(raw[key]);
    if (value !== undefined) source[key] = value;
  }
  return source;
}

/** List the pages the user has added to the add-on. */
export async function fetchCustomSources(baseInput: string, signal?: AbortSignal): Promise<CustomSource[]> {
  const base = normalizeAddonUrl(baseInput);
  const raw = await requestJson(`${base}/sources`, { signal });
  if (!isRecord(raw) || !Array.isArray(raw.sources)) {
    throw new Error("The add-on sent a list of pages in an unexpected shape.");
  }
  return raw.sources.map(parseCustomSource);
}

/** Add a page recipe, or replace one when `id` is given. */
export async function saveCustomSource(
  baseInput: string,
  input: CustomSourceInput,
  id?: string,
  signal?: AbortSignal,
): Promise<CustomSource> {
  const base = normalizeAddonUrl(baseInput);
  const raw = await requestJson(id ? `${base}/sources/${encodeURIComponent(id)}` : `${base}/sources`, {
    method: id ? "PUT" : "POST",
    body: input,
    signal,
  });
  if (!isRecord(raw) || !isRecord(raw.source)) throw new Error("The add-on sent the saved page in an unexpected shape.");
  return parseCustomSource(raw.source);
}

export async function deleteCustomSource(baseInput: string, id: string, signal?: AbortSignal): Promise<void> {
  const base = normalizeAddonUrl(baseInput);
  await requestJson(`${base}/sources/${encodeURIComponent(id)}`, { method: "DELETE", signal });
}

export interface CustomSourcePreview {
  source: CustomSource;
  items: CatalogMeta[];
  streams: AddonStream[];
  streamError?: string;
}

export function parseCatalogMetas(rawMetas: unknown[], fallbackType: string): CatalogMeta[] {
  const metas: CatalogMeta[] = [];
  for (const m of rawMetas) {
    if (!isRecord(m) || typeof m.id !== "string" || typeof m.name !== "string") continue;
    metas.push({
      ...spokenLanguages(m),
      id: m.id,
      imdbId: imdbField(m),
      type: typeof m.type === "string" ? m.type : fallbackType,
      name: m.name,
      poster: typeof m.poster === "string" ? m.poster : undefined,
      background: typeof m.background === "string" ? m.background : undefined,
      description: typeof m.description === "string" ? m.description : undefined,
      releaseInfo: typeof m.releaseInfo === "string" ? m.releaseInfo : undefined,
    });
  }
  return metas;
}

/** Try a page recipe without saving it, returning a few items and streams. */
export async function previewCustomSource(baseInput: string, input: CustomSourceInput, signal?: AbortSignal): Promise<CustomSourcePreview> {
  const base = normalizeAddonUrl(baseInput);
  const raw = await requestJson(`${base}/sources/preview`, { method: "POST", body: input, signal });
  if (!isRecord(raw) || !isRecord(raw.source) || !Array.isArray(raw.items)) {
    throw new Error("The add-on sent a test result in an unexpected shape.");
  }
  return {
    source: parseCustomSource(raw.source),
    items: parseCatalogMetas(raw.items, "movie"),
    streams: parseStreams(Array.isArray(raw.streams) ? raw.streams : []).streams,
    streamError: optionalString(raw.streamError),
  };
}
