import { t } from "@/i18n";
import type { StremioAddon, StremioSource } from "@/types/api";
import { backend } from "./backend";
import { debridError } from "./debrid";
import { containerFromName, qualityFromText, type AddonMeta, type CatalogMeta, type AddonStream, type SeriesVideo } from "./openStreams";

// Only send a verified IMDb identifier, never a search phrase or a provider's private ID.
export function videoIdFor(item: CatalogMeta, meta: AddonMeta | null, episode: SeriesVideo | null) {
  const links = [meta?.externalUrl, meta?.["x-kinora"]?.pageUrl, meta?.["x-kinora"]?.archiveUrl];
  const imdb = [item.imdbId, meta?.imdbId, item.id, meta?.id, episode?.id.split(":")[0]]
    .find((s) => s && /^tt\d{5,10}$/.test(s))
    ?? links.map((url) => url?.match(/^https?:\/\/(?:www\.|m\.)?imdb\.com\/title\/(tt\d{5,10})(?:[/?#]|$)/i)?.[1]).find(Boolean);
  if (!imdb) return;
  if (item.type === "movie") return imdb;
  if (item.type === "series" && episode && Number.isInteger(episode.season) && Number.isInteger(episode.episode)) {
    return `${imdb}:${episode.season}:${episode.episode}`;
  }
}

export function asStream(addon: StremioAddon, video: string, s: StremioSource): AddonStream {
  const info = [s.name, s.title, s.filename].join(" ");
  const filename = s.filename || addon.name;
  return {
    addonId: addon.id,
    sourceLabel: addon.name,
    kind: s.hash ? "torrent" : "direct",
    url: s.hash
      ? "magnet:?xt=urn:btih:" + s.hash + (s.fileIdx == null ? "" : "&so=" + s.fileIdx)
      : `stremio:${addon.id}/${s.key}`,
    stremio: s.hash ? undefined : { kind: "stremio", addon: addon.id, video, key: s.key, filename, cached: s.cached },
    filename, size: s.size ?? undefined, name: s.name, title: s.title,
    audioLanguages: s.audioLanguages, subtitleLanguages: s.subtitleLanguages,
    quality: qualityFromText(info) || (s.hash ? "Torrent" : "HTTPS"),
    container: /\.[a-z0-9]{2,5}$/i.test(filename) ? containerFromName(filename) : "",
    codecs: info,
  };
}

export async function addonSources(addon: StremioAddon, video: string, refresh = false, signal?: AbortSignal) {
  const sources = await backend.stremioStreams(addon.id, video, refresh, signal);
  signal?.throwIfAborted();
  return sources.map((s) => asStream(addon, video, s));
}

export function addonError(error: unknown) {
  const code = (error as Error)?.message;
  if (code?.startsWith("rd_")) return debridError(error);
  switch (code) {
    case "addon_native": return t("Open the Kinora app to install Stremio add-ons.");
    case "addon_url": return t("Use a public HTTPS or stremio:// link ending in /manifest.json.");
    case "addon_manifest": return t("This add-on does not provide movie or series streams for IMDb IDs.");
    case "addon_config": return t("Configure the add-on first, then paste its manifest link.");
    case "addon_auth": return t("The add-on denied access. Check its configuration and credentials.");
    case "addon_limit": return t("The add-on is rate limiting requests. Try again later.");
    case "addon_removed": return t("This add-on was removed. Choose another source.");
    case "addon_source": return t("This stream is no longer available. Choose another source.");
    case "addon_full": return t("Remove an add-on before installing another one.");
    default: return t("The add-on did not respond with valid data. Try again later.");
  }
}
