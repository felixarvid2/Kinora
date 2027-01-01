import { t } from "@/i18n";
import { formatTime } from "@/lib/format";
import { toast } from "@/stores/toasts";
import type { OpenResult, SavedStream, StreamReplay } from "@/types/api";
import { addonError } from "./stremio";
import { debridError } from "./debrid";
import { backend } from "./backend";
import type { AddonMeta, AddonStream } from "./openStreams";
import { safeEpisodeFile } from "./sourceOrder";
import { torrentHash } from "./rdPlus";
import { beginHealth } from "./playbackHealth";
import { measureStartup, trackAttempt } from "./startupTimes";
import { rememberArtwork, streamCard } from "./resumeArtwork";
import { type CloudFailure, parseStreamLocation } from "./streamResume";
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
export function permanentSource(stream: Pick<AddonStream, "kind" | "url">, plugin: boolean): string | null {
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

// Only compare releases returned for a single catalogue entry. Even within
// that entry, an explicit alternate cut is not interchangeable with another
// cut or an unmarked file. The native duration check stays in effect too.
export function edition(name: string) {
  const text = name.replaceAll("_", " ");
  return [
    /\bextended\b/i, /\bdirector['’]?s?[ .-]+cut\b/i, /\btheatrical\b/i, /\bunrated\b/i,
    /\bfinal[ .-]+cut\b/i, /\bspecial[ .-]+edition\b/i, /\buncut\b/i, /\bremix\b/i,
    /\bIMAX\b/i, /\buncensored\b/i, /\b(?:fan|alternate)[ .-]?(?:edit|cut)\b/i,
  ].map((pattern) => Number(pattern.test(text))).join("");
}

export interface Selection {
  clickedAt?: number;
  edition?: string;
  automatic?: boolean;
  autoplay?: boolean;
  spokenLanguage?: string;
  stremio?: import("@/types/api").StremioReplay;
  addonId?: string;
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
  viaDebrid?: boolean;
  debridFile?: { id: string; fileId: number };
  images: (string | undefined)[];
}

export function cloudSourceKey(stream: Pick<AddonStream, "stremio" | "kind" | "url"> | Selection) {
  const { stremio, kind } = stream;
  if (stremio) return JSON.stringify([stremio.addon, stremio.key]);
  const url = "source" in stream ? stream.source : stream.url;
  const hash = torrentHash({ kind, url });
  if (!hash) return;
  // A reported cache hit applies to a whole pack. A successful or failed
  // open applies only to the selected file. Do not retain tracker parameters.
  const index = new URLSearchParams(url.slice(8)).get("so");
  return index && /^\d+$/.test(index) ? hash + "/" + index : hash;
}

export class UnavailableSource extends Error {}

export class UnavailableCloudSource extends UnavailableSource {
  readonly failure: CloudFailure;
  constructor(selection: Selection) {
    super(t("This Real-Debrid source is no longer available. Choose another source."));
    this.failure = { location: selection.location, key: cloudSourceKey(selection) };
  }
}

export function isCloudSourceError(code: string) {
  return ["addon_source", "rd_expired", "rd_file", "rd_episode", "rd_content", "rd_range"].includes(code);
}

function cloudError(selection: Selection, error: unknown) {
  const code = error instanceof Error ? error.message : "";
  // Authentication, rate limits and connection problems need their own
  // remedies. Only a source-specific failure warrants a new lookup.
  if ((selection.stremio?.cached || selection.debridFile || selection.viaDebrid)
    && isCloudSourceError(code)) {
    return new UnavailableCloudSource(selection);
  }
  if (selection.automatic && code === "addon_source") return new UnavailableSource(addonError(error));
  return new Error(selection.stremio ? addonError(error) : debridError(error), { cause: error });
}

/** Both the library and Streams must start a fresh torrent session and
 * report the same catalogue identity for resume, Cast and subtitle matching. */
export async function openCatalogueStream(selection: Selection, signal: AbortSignal, previous?: string, startPaused = false) {
  if (signal.aborted) return;
  const failed = trackAttempt();
  const health = beginHealth("stream", selection.clickedAt);
  try {
    const result = await startStream(selection, signal, previous, startPaused);
    if (!result) health?.cancel();
    return result;
  } catch (error) {
    if (signal.aborted) health?.cancel();
    else health?.fail(error instanceof UnavailableSource ? "addon_source" : error);
    if (!signal.aborted) failed(error instanceof UnavailableSource ? "sourceUnavailable" : "streamStart");
    throw error;
  }
}

async function startStream(selection: Selection, signal: AbortSignal, previous: string | undefined, startPaused: boolean) {
  const { location, title, year, images, torrent } = selection;
  const key = parseStreamLocation(location);
  if (!key) throw new Error(t("Invalid stream"));
  let { source, filename } = selection;
  const unexpected = (name: string, url: string) => (selection.autoplay || selection.automatic)
    && key.episode && !safeEpisodeFile(name, url, title, key.episode);
  if (unexpected(filename, source)) {
    throw new Error(t("This file is for a different episode. Choose another source."));
  }
  let size: number | undefined;
  const file = selection.debridFile;
  let result: OpenResult;
  if (signal.aborted) return;
  // Enforce this independently of ranking. Never turn a failed cloud open
  // into a peer connection or a transfer on the viewer's account.
  if (selection.automatic && (selection.torrent || selection.kind === "torrent") && !selection.viaDebrid) {
    throw new Error(t("Choose a torrent to start peer-to-peer playback."));
  }
  const record = measureStartup(selection.viaDebrid || file || selection.stremio?.cached
    ? "Real-Debrid" : selection.stremio ? "Stremio" : torrent ? "BitTorrent" : "HTTPS");
  if (selection.stremio) {
    // An add-on replay identifies the episode separately from its display
    // filename. Reject stale entries even when the file has an opaque name.
    const [imdb, season, episode, extra] = selection.stremio.video.split(":");
    if (extra != null || (/^tt\d+$/.test(key.itemId) && imdb !== key.itemId)
        || (key.episode ? season !== String(key.episode.season) || episode !== String(key.episode.episode) : season != null)) {
      throw new Error(t("This file is for a different episode. Choose another source."));
    }
    result = await backend.stremioPlay(selection.stremio, location, title, previous, signal, startPaused)
      .catch((e) => { throw cloudError(selection, e); });
  } else if (selection.viaDebrid || file) {
    try {
      const openMagnet = selection.automatic ? backend.debridPlayExisting : backend.debridPlayTorrent;
      const opened = file
        ? await backend.debridPlay(file.id, file.fileId, location, title, previous, signal, startPaused)
        : await openMagnet({ source, filename, ...key.episode }, location, title, previous, signal, startPaused);
      result = opened;
      filename = opened.filename || filename;
      size = opened.size;
    } catch (e) {
      throw cloudError(selection, e);
    }
  } else {
    let replay: StreamReplay | undefined;
    if (selection.automatic) {
      await backend.checkPlaySource(source).catch((e) => {
        const code = (e as Error).message;
        if (code === "addon_source") throw new UnavailableSource(addonError(e));
        if (code === "addon_auth") throw new Error(t("This source requires permission to play."), { cause: e });
        if (code === "addon_limit") throw new Error(t("Too many requests. Try again later."));
        throw new Error(t("Could not check the video. Check your connection or choose a source."), { cause: e });
      });
      if (signal.aborted) return;
    }
    if (torrent) {
      const opened = await backend.streamPluginTorrent({ source, filename, ...key.episode }, location);
      if (signal.aborted || unexpected(opened.filename, opened.url)) {
        void backend.retireStreamTorrent(opened.url).catch(() => {});
        if (signal.aborted) return;
        throw new Error(t("This file is for a different episode. Choose another source."));
      }
      source = opened.url;
      filename = opened.filename;
      size = opened.size;
      const hash = opened.infoHash === undefined ? torrentHash({ kind: selection.kind, url: selection.source }) : opened.infoHash;
      if (hash) replay = { kind: "torrent", hash, filename };
    } else if (selection.kind === "direct" && permanentSource({kind: "direct", url: source}, false)) {
      replay = { kind: "direct", url: source };
    }
    try {
      result = await backend.playStream(location, source, title, previous, replay, startPaused);
    } catch (error) {
      if (torrent) void backend.retireStreamTorrent(source).catch(() => {});
      throw error;
    }
  }
  if (!signal.aborted) record();
  await rememberArtwork(location, title, images, torrent && !file && !selection.viaDebrid ? filename : undefined);
  rememberStream({
    location, filename, size, title: key.episode ? title.split(" · ")[0]! : title,
    year: year ?? undefined, imdbId: /^tt\d{5,10}$/.test(key.itemId) ? key.itemId : undefined,
    ...key.episode,
  });
  if (!signal.aborted && result.start > 1) toast.info(t("Saved position · {time}", { time: formatTime(result.start) }));
  return { ...result, filename };
}

// Reopen the exact file, leaving other encodes for the viewer to choose.
// A cloud file always goes through debridPlay (fresh link, no addMagnet).
export async function replaySelection(location: string, replay: StreamReplay | null, title?: string | null): Promise<Selection | null> {
  const card = await streamCard(location);
  if (!replay) {
    // Older versions only recorded the source if the viewer explicitly saved
    // it. Don't silently start P2P for an unknown Real-Debrid history entry.
    const [item] = await backend.savedStreams(location);
    if (!item?.source || (item.kind === "torrent" && await backend.debridConnected())) return null;
    return { ...item, source: item.source, torrent: item.kind === "torrent", images: card?.images ?? [item.poster ?? undefined] };
  }
  const filename = replay.kind === "direct" ? replay.url.split("/").pop() || "" : replay.filename;
  const name = card?.title || title || filename || location;
  return {
    location, title: name, filename: filename || name, year: null, quality: "",
    kind: replay.kind === "direct" || replay.kind === "stremio" ? "direct" : "torrent",
    ...(replay.kind === "stremio" ? { stremio: replay, addonId: replay.addon } : {}),
    torrent: replay.kind === "torrent", viaDebrid: replay.kind === "debrid",
    debridFile: replay.kind === "debrid" ? { id: replay.id, fileId: replay.fileId } : undefined,
    source: replay.kind === "direct" ? replay.url : replay.kind === "torrent" ? replay.hash : replay.kind === "stremio" ? "stremio:" + replay.key : "",
    images: card?.images ?? [],
  };
}
