import type { AppSettings, PlaybackSnapshot, StreamSegments } from "@/types/api";
import { backend } from "./backend";
import { skipTarget } from "./segments";
import { parseStreamLocation } from "./streamResume";

// The controller and the visible player can start the same lookup on
// the same tick. Never key by a private playback address.
const pending = new Map<string, Promise<StreamSegments | null>>();
let latest: { location: string; markers: StreamSegments; fetched: number } | undefined;

export function requestMarkers(location: string, reuse = false) {
  if (reuse && latest?.location === location && Date.now() - latest.fetched < 3600000) {
    return Promise.resolve(latest.markers);
  }
  const item = parseStreamLocation(location);
  if (!item || !/^tt\d{7,8}$/.test(item.itemId)) return Promise.resolve(null);
  const existing = pending.get(location);
  if (existing) return existing;
  const ep = item.episode;
  const request = backend.streamSegments(item.itemId, ep && [ep.season, ep.episode])
    .then(markers => {
      if (markers) latest = { location, markers, fetched: Date.now() };
      return markers;
    }).catch(() => null).finally(() => pending.delete(location));
  pending.set(location, request);
  return request;
}

/** One decision per playback, independent of which player view is visible.
 * A late lookup can update the markers but can never issue a seek. Only an
 * active tick at the intro can do so, after resume and buffering finish. */
export function introSkipper() {
  let session: { location: string; done: boolean; position?: number; markers?: StreamSegments | null; lookup?: Promise<StreamSegments | null> } | undefined;
  return {
    ended(location: string) {
      if (session?.location === location) session = undefined;
    },
    target(s: PlaybackSnapshot, settings?: AppSettings | null) {
      const location = s.location;
      if (!location || s.idle) return;
      if (session?.location !== location) session = { location, done: false };
      if (session.done || !settings?.playback.auto_skip_intro || s.buffering || s.checkingResume || s.resumeReview || s.paused
        || !s.duration || s.position < 0 || !s.hasVideo && !s.castDevice) return;
      if (session.position != null && s.position + 2 < session.position) session.done = true;
      session.position = s.position;
      if (s.position >= s.duration / 2) session.done = true;
      if (session.done) return;
      const jump = skipTarget(s, settings.metadata.online_lookup ? session.markers ?? null : null, false);
      if (jump?.kind === "intro" && !jump.estimate && jump.seconds < s.duration - 2) {
        session.done = true;
        return jump.seconds;
      }
      if (!session.lookup && settings.metadata.online_lookup && parseStreamLocation(location)?.episode) {
        const owner = session;
        owner.lookup = requestMarkers(location);
        void owner.lookup.then(markers => { owner.markers = markers; });
      }
    },
  };
}
