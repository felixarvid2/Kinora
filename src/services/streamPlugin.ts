import { rememberPublicPage, rememberPublicTitles } from "./localSuggestions";
import { MetadataCache } from "./metadataCache";
import { releaseDate } from "./episodeDates";
import { validImage } from "./resumeArtwork";
import { profileKey } from "@/lib/profile";
// Loads an installed stream-provider plugin and exposes it as an in-process
// add-on, so the Streams page works without an HTTP server.

import { backend } from "./backend";
import { PLUGIN_ADDON_URL, setVirtualAddon } from "./openStreams";
import type { StreamPluginInfo } from "@/types/api";

export interface StreamPluginApi {
  manifest(): unknown;
  catalog(type: string, id: string, search: string, skip: number, genre?: string): Promise<unknown>;
  meta(type: string, id: string): Promise<unknown>;
  streams(type: string, id: string): Promise<unknown>;
  listSources(): unknown;
  addSource(input: unknown): unknown;
  updateSource(id: string, input: unknown): unknown;
  deleteSource(id: string): unknown;
  previewSource(input: unknown): Promise<unknown>;
  subtitles?(query: {
    filename?: string;
    videoSize?: number;
    imdbId?: string;
    type: "movie" | "series";
    title: string;
    year?: number;
    season?: number;
    episode?: number;
  }): Promise<unknown>;
}

export interface LoadedStreamPlugin {
  info: StreamPluginInfo;
  api: StreamPluginApi;
}

interface Bundle {
  create(host: unknown): StreamPluginApi;
}

interface HostResponse {
  status: number;
  url: string;
  contentType: string | null;
  body: string;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function decodePart(value: string): string {
  try {
    return decodeURIComponent(value);
  } catch {
    return value;
  }
}

function errorMessage(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

/** Load the requested running provider, defaulting to the first one. */
export async function loadStreamPlugin(expectedId?: string): Promise<LoadedStreamPlugin | null> {
  const plugins = await backend.streamPlugins();
  const info = expectedId ? plugins.find(p => p.id === expectedId) : plugins[0];
  if (!info) return null;
  const key = profileKey(`kinora.streamPlugin.${info.id}.`);
  const storage = {
    getItem(name: string): string | null {
      try {
        return localStorage.getItem(key + name);
      } catch {
        return null;
      }
    },
    setItem(name: string, value: string): void {
      try {
        localStorage.setItem(key + name, value);
      } catch {
        // Storage can be unavailable; the session still works.
      }
    },
    removeItem(name: string): void {
      try {
        localStorage.removeItem(key + name);
      } catch {
        // ignore
      }
    },
  };
  // The details and sources panes can request the same title together.
  // Episode sources also ask for the show's title again on every selection.
  // Share only public metadata within this plugin instance, never stream URLs.
  const pending = new Map<string, Promise<HostResponse>>();
  const titles = new MetadataCache<HostResponse>(12, 1024 * 1024, 60_000);
  // Open Streams keeps the episode title but currently drops the air date
  // and still image. Rejoin just those two fields from the matching
  // public metadata response, including for large shows above the body cache.
  const episodeInfo = new MetadataCache<Map<string, { released?: string; thumbnail?: string }>>(6, 768 * 1024, 60_000);
  const host = {
    fetch: async (url: string, init?: { headers?: Record<string, string> }): Promise<HostResponse> => {
      const headers = init?.headers ?? {};
      const anonymous = !Object.keys(headers).length;
      const title = anonymous && /^https:\/\/v3-cinemeta\.strem\.io\/meta\/(movie|series)\/(tt\d{5,10})\.json$/.exec(url);
      const catalog = anonymous && url.startsWith("https://v3-cinemeta.strem.io/catalog/");
      const archive = /^https:\/\/archive\.org\/metadata\/[a-zA-Z0-9._-]+$/.test(url)
        && Object.keys(headers).every((h) => ["accept", "user-agent"].includes(h.toLowerCase()));
      if (!title && !catalog && !archive) return backend.streamPluginFetch(info.id, { url, headers });
      const saved = title && titles.get(url);
      if (saved) return { ...saved };
      const key = archive ? JSON.stringify([url, headers]) : url;
      const running = pending.get(key);
      if (running) return running;
      const request = backend.streamPluginFetch(info.id, { url, headers }).then((response) => {
        if (catalog && info.id === "org.kinora.open-streams" && response.status === 200 && response.url === url) {
          rememberPublicPage(url,response.body);
        }
        if (title && response.status === 200 && response.url === url && response.body.length <= 4 * 1024 * 1024) {
          try {
            const meta = JSON.parse(response.body)?.meta;
            if (meta?.id === title[2] && meta.type === title[1] && typeof meta.name === "string" && meta.name.trim()) {
              if (info.id === "org.kinora.open-streams") rememberPublicTitles([meta]);
              if (response.body.length <= 512 * 1024) titles.put(url, { ...response }, response.body.length);
              if (info.id === "org.kinora.open-streams" && title[1] === "series" && Array.isArray(meta.videos)) {
                const episodes = new Map<string, { released?: string; thumbnail?: string }>();
                let size = 0;
                for (const entry of meta.videos) {
                  if (!isRecord(entry) || typeof entry.id !== "string") continue;
                  const parts = entry.id.split(":");
                  if (parts.length !== 3 || parts[0] !== title[2] || !/^\d+$/.test(parts[1]!) || !/^\d+$/.test(parts[2]!)) continue;
                  const released = releaseDate(entry.released);
                  const thumbnail = validImage(entry.thumbnail) ? entry.thumbnail : undefined;
                  episodes.set(entry.id, { released, thumbnail });
                  size += entry.id.length + (released?.length ?? 0) + (thumbnail?.length ?? 0) + 32;
                }
                episodeInfo.put(meta.id, episodes, size);
              }
            }
          } catch { /* Let the plugin handle the bad response. A retry must fetch again. */ }
        }
        return response;
      }).finally(() => pending.delete(key));
      pending.set(key, request);
      return request;
    },
    storage,
  };
  let bundle: Bundle;
  try {
    const factory = await backend.streamPluginFactory(info.id, info.version);
    bundle = factory(host) as Bundle;
  } catch (e) {
    throw new Error(`The ${info.name} plugin script could not be loaded: ${errorMessage(e)}`);
  }
  if (!bundle || typeof bundle.create !== "function") {
    throw new Error(`The ${info.name} plugin script has no create function`);
  }
  const api = bundle.create(host);
  if (info.id === "org.kinora.open-streams") {
    const meta = async (type: string, id: string) => {
      const result = await api.meta(type, id);
      if (type !== "series" || !isRecord(result) || !isRecord(result.meta) || result.meta.id !== id
        || !Array.isArray(result.meta.videos)) return result;
      const dates = episodeInfo.get(id);
      if (!dates) return result;
      const videos = result.meta.videos.map((video: unknown) => {
        if (!isRecord(video) || typeof video.id !== "string" || video.id !== id + ":" + video.season + ":" + video.episode) return video;
        const info = dates.get(video.id);
        return info ? { ...video, released: video.released ?? info.released, thumbnail: video.thumbnail ?? info.thumbnail } : video;
      });
      return { ...result, meta: { ...result.meta, videos } };
    };
    return { info, api: { ...api, meta } };
  }
  return { info, api };
}

function pathExtras(raw: string | undefined): { search: string; skip: number; genre: string } {
  let search = "";
  let genre = "";
  let skip = 0;
  if (raw) {
    for (const pair of raw.split("&")) {
      const eq = pair.indexOf("=");
      const key = eq >= 0 ? decodePart(pair.slice(0, eq)) : decodePart(pair);
      const value = eq >= 0 ? decodePart(pair.slice(eq + 1)) : "";
      if (key === "genre") genre = value;
      if (key === "search") search = value.trim().slice(0, 100);
      if (key === "skip") {
        const n = Number(value);
        if (Number.isFinite(n) && n > 0) skip = Math.min(Math.floor(n), 480);
      }
    }
  }
  return { search, skip, genre };
}

/** A virtual add-on handler that answers the Stremio routes from a plugin API. */
export function makeVirtualAddon(plugin: LoadedStreamPlugin) {
  return async (path: string, init?: { method?: string; body?: unknown }): Promise<{ status: number; body: unknown }> => {
    const method = (init?.method ?? "GET").toUpperCase();
    let body: unknown = init?.body;
    if (typeof init?.body === "string") {
      try {
        body = JSON.parse(init.body) as unknown;
      } catch {
        return { status: 400, body: { error: "the request body is not valid JSON" } };
      }
    }
    const pathname = path.split("?")[0] || "/";
    try {
      if (pathname === "/manifest.json") {
        return { status: 200, body: plugin.api.manifest() };
      }
      if (pathname.startsWith("/catalog/")) {
        const match = /^\/catalog\/([^/]+)\/([^/]+?)(?:\/(.+))?\.json$/.exec(pathname);
        if (!match) return { status: 404, body: { error: "not found" } };
        const type = decodePart(match[1]!);
        const id = decodePart(match[2]!);
        if (type !== "movie" && type !== "series") return { status: 404, body: { error: "unknown catalog" } };
        const { search, skip, genre } = pathExtras(match[3]);
        return { status: 200, body: await plugin.api.catalog(type, id, search, skip, genre) };
      }
      if (pathname.startsWith("/meta/")) {
        const match = /^\/meta\/([^/]+)\/(.+)\.json$/.exec(pathname);
        if (!match) return { status: 404, body: { error: "not found" } };
        const type = decodePart(match[1]!);
        const id = decodePart(match[2]!);
        if (type !== "movie" && type !== "series") return { status: 404, body: { error: "unknown item" } };
        return { status: 200, body: await plugin.api.meta(type, id) };
      }
      if (pathname.startsWith("/stream/")) {
        const match = /^\/stream\/([^/]+)\/(.+)\.json$/.exec(pathname);
        if (!match) return { status: 404, body: { error: "not found" } };
        const type = decodePart(match[1]!);
        const id = decodePart(match[2]!);
        if (type !== "movie" && type !== "series") {
          return { status: 200, body: { streams: [] } };
        }
        try {
          return { status: 200, body: await plugin.api.streams(type, id) };
        } catch {
          return { status: 200, body: { streams: [] } };
        }
      }
      if (pathname === "/sources" && (method === "GET" || method === "HEAD")) {
        return { status: 200, body: plugin.api.listSources() };
      }
      if (pathname === "/sources" && method === "POST") {
        return { status: 201, body: plugin.api.addSource(body) };
      }
      if (pathname === "/sources/preview" && method === "POST") {
        return { status: 200, body: await plugin.api.previewSource(body) };
      }
      const sourceMatch = /^\/sources\/([^/]+)$/.exec(pathname);
      if (sourceMatch) {
        const id = decodePart(sourceMatch[1]!);
        if (method === "PUT") return { status: 200, body: plugin.api.updateSource(id, body) };
        if (method === "DELETE") {
          const answer = plugin.api.deleteSource(id);
          if (isRecord(answer) && answer.ok === false) {
            return { status: 404, body: { error: `there is no source with id "${id}"` } };
          }
          return { status: 200, body: answer };
        }
      }
      return { status: 404, body: { error: "not found" } };
    } catch (e) {
      return { status: 400, body: { error: errorMessage(e) } };
    }
  };
}

/** Make the plugin the active add-on client while its page is open. */
export function activateStreamPlugin(plugin: LoadedStreamPlugin) {
  setVirtualAddon(makeVirtualAddon(plugin));
  return PLUGIN_ADDON_URL;
}

export function deactivateStreamPlugin() {
  setVirtualAddon(null);
}
