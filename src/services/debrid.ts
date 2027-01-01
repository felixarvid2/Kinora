import { t } from "@/i18n";
import { beginHealth } from "./playbackHealth";
import { backend } from "./backend";
import { rememberArtwork, streamCard } from "./resumeArtwork";
import { rememberStream } from "./subtitleMatch";

// Re-resolve the file on every open. Never store a temporary unrestricted URL.
function cloudLocation(id: string, fileId: number) {
  return `kinora-stream://v1/real-debrid/movie/${id}.${fileId}`;
}

export function cloudFile(location: string) {
  const match = /^kinora-stream:\/\/v1\/real-debrid\/movie\/([A-Za-z0-9]+)\.(\d+)$/.exec(location);
  return match ? { id: match[1]!, fileId: Number(match[2]) } : null;
}

export async function playCloudFile(id: string, fileId: number, name?: string | null, signal?: AbortSignal) {
  const location = cloudLocation(id, fileId);
  const health = beginHealth("stream");
  let title: string;
  try {
    title = name || (await streamCard(location))?.title || "Real-Debrid";
    await backend.debridPlay(id, fileId, location, title, undefined, signal);
    signal?.throwIfAborted();
  } catch (error) {
    if (signal?.aborted) health?.cancel();
    else health?.fail(error);
    throw error;
  }
  rememberStream({ location, filename: title, title });
  await rememberArtwork(location, title, []);
}

export function debridError(error: unknown) {
  switch ((error as Error)?.message) {
    case "rd_episode": return t("This file is for a different episode. Choose another source.");
    case "rd_access": return t("Real-Debrid denied access. Check your account and whether your VPN or IP address is allowed.");
    case "rd_expired": return t("The Real-Debrid link has expired. Open the file again in My torrents.");
    case "rd_network": return t("Could not read the video from Real-Debrid. Check your connection and try again.");
    case "rd_content": return t("Real-Debrid returned an empty file, an archive or an error page. Choose another video.");
    case "rd_local": return t("Kinora could not start the local video stream. Restart the app and try again.");
    case "rd_range": return t("Real-Debrid could not read this position in the video. Choose another file.");
    case "rd_player": return t("The player could not open this Real-Debrid video. Try another file or format.");
    case "rd_auth": return t("Check your Real-Debrid API token or reconnect your account.");
    case "rd_store": return t("Could not access the device keychain.");
    case "rd_browser": return t("Open real-debrid.com/apitoken in your browser.");
    case "rd_file": return t("No matching video is available. Check the files in Real-Debrid.");
    case "rd_limit": return t("Real-Debrid is busy. Please try again later.");
    case "rd_premium": return t("Check your Real-Debrid subscription and traffic allowance.");
    case "rd_pending": return t("Real-Debrid is preparing this torrent. Check its progress in Settings → Streams → Real-Debrid.");
    case "rd_magnet": return t("Real-Debrid needs a supported magnet link.");
    default: return t("Real-Debrid could not complete the request. Please try again.");
  }
}

export function debridStatus(status: string, progress: number) {
  switch (status) {
    case "downloaded": return t("Ready to play");
    case "waiting_files_selection": return t("Select a file");
    case "dead": case "error": case "magnet_error": case "virus": return t("Unavailable");
    case "downloading": return t("Downloading") + " · " + Math.floor(progress) + "%";
    default: return t("Preparing…");
  }
}
