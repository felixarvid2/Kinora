import { t } from "@/i18n";
import { formatTime } from "@/lib/format";
import { toast } from "@/stores/toasts";
import type { SavedStream } from "@/types/api";
import { backend } from "./backend";
import type { AddonMeta, AddonStream } from "./openStreams";
import { rememberArtwork } from "./resumeArtwork";
import { parseStreamLocation } from "./streamResume";
import { rememberStream } from "./subtitleMatch";

// The downloader needs a whole file, not a playlist of segments.
export function canDownload(kind: AddonStream["kind"], url: string) {
  if (kind === "torrent") {
    return /^(magnet:\?|https:\/\/|http:\/\/(?:127\.0\.0\.1|localhost):\d+\/torrent\/)/.test(url);
  }
  return url.startsWith("https://") && !/\.(?:m3u8|mpd|torrent)(?:[?#]|$)/i.test(url);
}

// Proxy URLs, signed links and credentials shouldn't travel with a bookmark.
// The catalogue ID still lets us request a fresh source for these entries.
export function permanentSource(stream: AddonStream, plugin: boolean): string | null {
  if (stream.kind === "torrent" && !plugin) return null;
  if (stream.kind === "torrent" && stream.url.startsWith("magnet:?")) return stream.url;
  const url = new URL(stream.url);
  if (url.protocol !== "https:" || url.username || url.password || url.search || url.hash) return null;
  return stream.url;
}

export function sameSource(saved: SavedStream, stream: AddonStream) {
  if (saved.kind !== stream.kind || saved.filename !== stream.filename) return false;
  if (saved.source?.startsWith("magnet:?")) {
    const hash = new URL(saved.source).searchParams.get("xt");
    return hash ? hash === new URL(stream.url).searchParams.get("xt") : saved.source === stream.url;
  }
  return saved.source ? saved.source === stream.url : saved.quality === stream.quality;
}

export interface Selection {
  kind: AddonStream["kind"];
  quality: string;
  container?: string;
  codecs?: string;
  baseUrl?: string;
  meta?: AddonMeta;
  location: string;
  title: string;
  year: number | null;
  filename: string;
  source: string;
  torrent: boolean;
  images: (string | undefined)[];
}

/** Both the library and Streams must start a fresh torrent session and
 * report the same catalogue identity for resume, Cast and subtitle matching. */
export async function openCatalogueStream(selection: Selection, signal: AbortSignal, previous?: string) {
  const { location, title, year, images, torrent } = selection;
  const key = parseStreamLocation(location);
  if (!key) throw new Error(t("Invalid stream"));
  let { source, filename } = selection;
  let size: number | undefined;
  if (torrent) {
    const opened = await backend.streamPluginTorrent({ source, filename, ...key.episode });
    if (signal.aborted) return;
    source = opened.url;
    filename = opened.filename;
    size = opened.size;
  }
  if (signal.aborted) return;
  const result = await backend.playStream(location, source, title, previous);
  await rememberArtwork(location, title, images, torrent ? filename : undefined);
  rememberStream({
    location, filename, size, title: key.episode ? title.split(" · ")[0]! : title,
    year: year ?? undefined, imdbId: /^tt\d{5,10}$/.test(key.itemId) ? key.itemId : undefined,
    ...key.episode,
  });
  if (!signal.aborted && result.start > 1) toast.info(t("Resuming at {time}", { time: formatTime(result.start) }));
  return result;
}
