import { useMemo } from "react";
import { artUrl, backend } from "@/services/backend";
import { episodeCode } from "@/services/openStreams";
import { validImage } from "@/services/resumeArtwork";
import { nextEpisode } from "@/services/streamEpisodes";
import { parseStreamLocation } from "@/services/streamResume";
import { cancelAutoplay, preparedMetadata, usePlayer } from "@/stores/player";
import { useSettings } from "@/stores/settings";
import type { PlaybackSnapshot, QueueEntry } from "@/types/api";
import { useLoad } from "./useLoad";
import { useOnline } from "./useOnline";

async function queuedItem(entry: QueueEntry, online: boolean) {
  if (entry.itemId != null && entry.kind === "episode") {
    const [item] = await backend.listItems({ ids: [entry.itemId], kinds: ["episode"], limit: 1 });
    if (item?.id === entry.itemId) return item;
  }
  if (!online) return;
  const remote = /^(https?:\/\/[^/]+)\/api\/items\/(\d+)\/stream$/.exec(entry.location);
  if (!remote) return;
  const server = (await backend.remoteServers()).find(s => s.url === remote[1]);
  if (!server) return;
  const item = await backend.remoteItem(server.id, Number(remote[2]));
  if (item.id === Number(remote[2]) && item.kind === "episode") return item;
}

/** Prepare only a picture and a label, never a new media request. */
export function useEpisodePreview(s: PlaybackSnapshot) {
  const autoplay = useSettings(state => state.settings?.playback.autoplay_stream_episodes);
  const hide = useSettings(state => state.settings?.interface.hide_spoilers);
  const connected = useOnline();
  const images = !!useSettings(state => state.settings?.metadata.online_lookup) && connected;
  const episode = usePlayer(p => p.episode);
  const queue = usePlayer(p => p.queue);
  const location = s.location;
  const remaining = Math.ceil((s.duration ?? 0) - s.position);
  const ready = !!location && !s.idle && !s.checkingResume && !s.resumeReview && remaining > 0 && remaining <= 15
    && queue?.repeat === "off" && !queue.stopAfterCurrent;
  const queued = ready && queue.hasNext && queue.current != null && queue.entries[queue.current]?.location === location
    ? queue.entries[queue.current + 1] : undefined;
  const stream = ready && autoplay && !queue.hasNext && episode?.location === location ? episode : undefined;
  const preview = useLoad(async () => {
    if (queued) return { location: queued.location, item: await queuedItem(queued, images) };
    if (stream && !stream.meta) return { location: stream.location, meta: await preparedMetadata(stream.location) };
    return null;
  }, [queued?.location, queued?.itemId, stream?.location, stream?.meta, images]);
  const meta = stream?.meta ?? (preview.data?.location === location ? preview.data?.meta : undefined);
  const next = useMemo(() => {
    const key = location && parseStreamLocation(location);
    return key && key.episode && meta && nextEpisode(meta.videos ?? [], key.episode);
  }, [location, meta]);

  if (!ready || remaining > 10 || s.paused || s.buffering) return;
  if (queued) {
    const item = preview.data?.location === queued.location && preview.data.item;
    if (!item && queued.kind !== "episode") return;
    const image = item && (!hide || item.watched) && artUrl(item.poster);
    const label = item && item.episodeNumber != null ? episodeCode(item.seasonNumber ?? 1, item.episodeNumber) : queued.subtitle;
    return {
      remaining, title: [label, item ? item.title : queued.title].filter(Boolean).join(" · "),
      picture: image || undefined,
      cancel: () => void usePlayer.getState().queueCommand({ type: "stop_after_current", location }),
    };
  }
  if (stream && (next || !meta)) {
    const picture = images && [!hide && next && next.thumbnail, meta?.background, meta?.poster].find(validImage);
    return {
      remaining, picture: picture || undefined,
      title: next ? episodeCode(next.season, next.episode) + " · " + next.title : undefined,
      cancel: () => {
        if (usePlayer.getState().episode?.location !== location) return;
        cancelAutoplay();
        usePlayer.setState({ episode: null });
      },
    };
  }
}
