import type { PlaybackSnapshot, PlayerCommand, QueueView } from "@/types/api";
import { profileKey } from "@/lib/profile";
import { backend } from "./backend";
import { preferences, rememberTrack, seriesTracks, type TrackKey } from "./seriesTracks";

type State = { snapshot: PlaybackSnapshot | null; queue: QueueView | null };

async function identify(location: string, queue: QueueView): Promise<TrackKey | undefined> {
  const entry = queue.current != null && queue.entries[queue.current];
  if (!entry || entry.location !== location) return;
  const key = (scope: string, show: number, item: number) => ({
    series: profileKey("kinora.libraryTracks.v1.") + scope + "." + show, episode: String(item),
  });
  if (entry.showId && entry.itemId) return key("local", entry.showId, entry.itemId);
  const remote = /^(https?:\/\/[^/]+)\/api\/items\/(\d+)\/stream$/.exec(location);
  if (!remote) return;
  const server = (await backend.remoteServers()).find(r => r.url === remote[1]);
  if (!server) return;
  const item = await backend.remoteItem(server.id, Number(remote[2]));
  if (item.kind !== "episode" || item.id !== Number(remote[2]) || !item.parentId) return;
  const season = await backend.remoteItem(server.id, item.parentId);
  if (season.id !== item.parentId || season.kind !== "season" || season.libraryId !== item.libraryId || !season.parentId) return;
  return key("server." + server.id + "." + server.createdAt, season.parentId, item.id);
}

/** Restore on a library queue change even if the native player advanced
 * without the Streams page. A late server reply never overrides a manual
 * selection or affects a replacement movie. */
export function libraryTracks() {
  let active: { location: string; key: Promise<TrackKey | undefined>; manual: boolean; resolved?: TrackKey } | undefined;
  return {
    resolved(location: string) { return active?.location === location ? active.resolved : undefined; },
    keyFor(location: string) { return active?.location === location ? active.key : undefined; },
    clear() { active = undefined; },
    observe({ snapshot: s, queue }: State) {
      const location = s?.location;
      if (!location || s.idle || s.castDevice || location.startsWith("kinora-stream://")) {
        active = undefined;
        return;
      }
      if (active?.location === location || !queue || queue.current == null || queue.entries[queue.current]?.location !== location
          || s.checkingResume || s.resumeReview || s.buffering || !s.tracks.length || !s.hasVideo) return;
      const owner = { location, key: identify(location, queue).catch(() => undefined), manual: false };
      active = owner;
      void owner.key.then(async key => {
        if (!key || active !== owner) return;
        active.resolved = key;
        if (owner.manual) return;
        const saved = preferences(location, key);
        if (!saved.override && !Object.keys(saved.defaults ?? {}).length) return;
        // A file checkpoint wins over defaults chosen on another episode.
        const resume = s.position > 1;
        if (resume && !saved.override && saved.secondary === undefined) return;
        for (const command of seriesTracks(s, resume ? s.position : 0, undefined, undefined, key)) {
          if (active !== owner || owner.manual) return;
          await backend.player(command);
        }
      }).catch(() => { /* Keep native defaults if this edition lacks a track. */ });
    },
    remember(s: PlaybackSnapshot, command: PlayerCommand) {
      const owner = active;
      if (!owner || owner.location !== s.location || !["set_audio_track", "set_subtitle_track", "set_secondary_subtitle_track",
          "set_audio_delay", "set_subtitle_delay"].includes(command.type)) return;
      owner.manual = true;
      void owner.key.then(key => { if (key) rememberTrack(s, command, key); });
    },
  };
}
