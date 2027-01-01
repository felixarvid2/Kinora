import { recordRoute, type ConfirmedRoute, type Delivery } from "@/services/castDelivery";
import { beginHealth, castMilestone, classifyFailure, endHealth, localMilestone, observeHealth, playTimestamp } from "@/services/playbackHealth";
import { castRetry, countFailure, observeCast } from "@/services/startupTimes";
import { introSkipper } from "@/services/autoIntro";
import { safeEpisodeFile } from "@/services/sourceOrder";
import { libraryTracks } from "@/services/libraryTracks";
import { learnOnProgress, playPreferences } from "@/services/playPreferences";
import { cleanupFinished, offlineTracks } from "@/services/offlineEpisodes";
import { mobileBudget } from "@/services/preloadPolicy";
import { isAndroid } from "@/lib/device";
import { matchingAudio, playingLanguage } from "@/services/episodeAudio";
import {
  choice as trackChoice, preferences, matchSubtitle, needsTrackCheck, nextTracks, preferenceKeys, playingTracks,
  preferredAudio, preferredSubtitle, rememberPlayedAudio, rememberTrack, seriesTracks, type TrackPreferences,
} from "@/services/seriesTracks";
import { debridError } from "@/services/debrid";
import { create } from "zustand";
import type { PlaybackSnapshot, PlayerCommand, QueueCommand, QueueView } from "@/types/api";
import { backend, on, PLAYER_ENDED_EVENT, PLAYER_ERROR_EVENT, PLAYER_STATE_EVENT, QUEUE_EVENT } from "@/services/backend";
import { cloudSourceKey, edition, isCloudSourceError, openCatalogueStream, type Selection, UnavailableCloudSource, UnavailableSource } from "@/services/savedStreams";
import { nextAudioLanguage, resolveNextEpisode, type EpisodeContext } from "@/services/streamEpisodes";
import { useSettings } from "./settings";
import { type CloudFailure, parseStreamLocation } from "@/services/streamResume";
import { toast } from "./toasts";
import { t, tn } from "@/i18n";

type CastTarget = Parameters<typeof backend.castStart>[0] & { quality: Parameters<typeof backend.castStart>[2] };

let offline: { id: number; location: string } | undefined;
let receiver: CastTarget | undefined;
export function rememberReceiver(target: CastTarget) { receiver = target; }

export function receiverOptions(snapshot: PlaybackSnapshot) {
  const settings = useSettings.getState().settings;
  if (!settings?.playback.cast_receiver_id || settings.playback.cast_receiver_id.toUpperCase() === "CC1AD845") return;
  return import("@/services/castPresentation").then(m => m.presentation(snapshot, settings)).catch(() => ({}));
}

interface Upcoming {
  title?: string;
  location?: string;
  failed?: boolean;
}

interface PlayerStore {
  audioReview?: { location: string; language: string; subtitle?: boolean; choose: (id?: number | null) => void };
  castError: string | null;
  castRoute?: Delivery;
  castQuality?: ConfirmedRoute[2];
  castReturn?: string;
  playingCloudKey?: string;
  cloudFailure?: CloudFailure;
  episode: EpisodeContext | null;
  upcoming: Upcoming | null;
  snapshot: PlaybackSnapshot | null;
  queue: QueueView | null;
  /** Why the player's state could not be read. */
  error: Error | null;
  /** Read the player's state and queue again. */
  refresh: () => Promise<void>;
  /** Start listening to backend player events. Returns a cleanup function. */
  connect: () => Promise<() => void>;
  open: (location: string, resume?: boolean) => Promise<boolean>;
  /** Play a library item (its best file). */
  playItem: (id: number, resume?: boolean) => Promise<boolean>;
  /** Play library items in this order (containers add everything in them). */
  playItems: (ids: number[], start?: number) => Promise<boolean>;
  playPlaylist: (id: number, start?: number) => Promise<boolean>;
  send: (command: PlayerCommand) => Promise<void>;
  queueCommand: (command: QueueCommand) => Promise<void>;
  /** Add library items after the current entry or at the end of the queue. */
  enqueue: (ids: number[], next: boolean) => Promise<void>;
  /** Previous entry, or back to the start when more than a few seconds in. */
  previous: () => Promise<void>;
}

/** "Resuming at 12:05" (minutes and seconds) for a resume position in seconds. */
function resumingAt(start: number): string {
  return t("Resuming at {time}", { time: `${Math.floor(start / 60)}:${String(Math.floor(start % 60)).padStart(2, "0")}` });
}

let learn: ReturnType<typeof learnOnProgress>;
const libraryLanguages = libraryTracks();
export async function activeTrackKey(location: string) {
  return preferenceKeys(location) ?? libraryLanguages.keyFor(location);
}

export const usePlayer = create<PlayerStore>((set, get) => ({
  castError: null,
  episode: null,
  upcoming: null,
  snapshot: null,
  queue: null,
  error: null,

  refresh: async () => {
    try {
      const [snapshot, queue] = await Promise.all([backend.playerState(), backend.queueState()]);
      set({ snapshot, queue, error: null });
    } catch (e) {
      set({ error: e as Error });
    }
  },

  connect: async () => {
    await get().refresh();
    let last: PlaybackSnapshot | undefined;
    let remembered: string | undefined;
    const intros = introSkipper();
    libraryLanguages.observe(get());
    window.addEventListener("kinora-preload-policy", cancelPreload);
    const offs = await Promise.all([
      useSettings.subscribe(({ settings }) => {
        if (!settings?.playback.preload_stream_episodes || !settings.playback.autoplay_stream_episodes) cancelPreload();
      }),
      on<void>("player://file-loaded", () => localMilestone("loaded")),
      on<void>("player://first-frame", () => localMilestone("firstFrame")),
      on<string>("cast-progress", castMilestone),
      on<PlaybackSnapshot>(PLAYER_STATE_EVENT, (snapshot) => {
        observeHealth(snapshot);
        if (learn?.(snapshot)) learn = undefined;
        const prior = get().snapshot;
        observeCast(snapshot, snapshot.location !== prior?.location || snapshot.castDevice !== prior?.castDevice);
        // mpv clears its tracks before EOF. Retain the last actual language,
        // even for default audio and when the user changes it during preload.
        const { episode: previous, queue } = get();
        const episode = previous && withPlayingLanguage(previous, snapshot);
        if (snapshot.location?.startsWith("kinora-stream://") && !snapshot.idle && !snapshot.checkingResume
          && snapshot.tracks.some((t) => t.kind === "audio" && t.id === snapshot.audioTrack)) last = snapshot;
        if (snapshot.location?.startsWith("kinora-stream://") && snapshot.location !== remembered
          && snapshot.position >= 1 && !snapshot.paused && !snapshot.idle && !snapshot.buffering
          && !snapshot.checkingResume && !snapshot.resumeReview && playingLanguage(snapshot)) {
          rememberPlayedAudio(snapshot);
          remembered = snapshot.location;
        }
        set({ snapshot, episode, error: null });
        libraryLanguages.observe(get());
        const seconds = intros.target(snapshot, useSettings.getState().settings);
        if (seconds !== undefined) void get().send({ type: "seek_to", seconds });
        if (episode) prepareNext(episode, queue, snapshot);
      }),
      on<ConfirmedRoute>("cast-route", (result) => {
        recordRoute(result);
        if (receiver?.address === result[0] && !receiver.streamServer) {
          receiver = { ...receiver, quality: result[2] };
        }
        set({ castRoute: result[1], castQuality: result[2], castReturn: undefined });
      }),
      on<boolean>("cast-retrying", (controlOnly) => {
        castMilestone("reconnecting");
        castRetry();
        toast.info(controlOnly ? t("Reconnecting the remote. Video may still be playing on TV.")
          : t("Reconnecting to Chromecast from your last position…"));
      }),
      on("cast-quality-rejected", () => toast.info(t("The TV rejected this quality. Restoring the previous setting…"))),
      on("cast-track-rejected", () => toast.info(t("The TV could not use this track. Restoring your previous track…"))),
      on("player://audio-effect-unavailable", () => toast.info(t("Audio effects are unavailable on this output."))),
      on<string>("cast-failed", (castError) => {
        endHealth(classifyFailure(castError));
        countFailure("castPlayback");
        set({ castError, castReturn: get().snapshot?.location ?? undefined });
      }),
      on("cast-subtitles-missing", () => {
        countFailure("castSubtitles");
        toast.info(t("The TV did not load the subtitles. Try another track in Subtitles."));
      }),
      on<{ location: string; message: string }>(PLAYER_ERROR_EVENT, (e) => {
        if (current(get().queue) === e.location) learn = undefined;
        if (get().snapshot?.location === e.location) endHealth(classifyFailure(e.message));
        countFailure("playback");
        // Only a source failure is eligible. Auth, network and rate limits
        // are never permission to try a different provider.
        const { playingCloudKey, queue } = get();
        const catalogue = parseStreamLocation(e.location);
        const direct = fallback?.location === e.location && fallback.direct && !/^(?:rd|addon)_/.test(e.message);
        if (catalogue && (isCloudSourceError(e.message) || direct) && current(queue) === e.location) {
          set({ cloudFailure: { location: e.location, key: playingCloudKey } });
          if (fallback?.location === e.location && last?.location === e.location && !last.paused
              && !last.castDevice && last.position > 0 && playPreferences().retry) {
            fallback.carry = playingTracks(last);
            if (!direct) fallback.direct = undefined;
            return;
          }
        }
        const title = catalogue && queue?.entries.find((entry) => entry.location === e.location)?.title;
        const name = title ?? e.location.split(/[\\/]/).pop() ?? e.location;
        const message = e.message.startsWith("rd_") ? debridError(new Error(e.message)) : e.message;
        toast.error(t("Could not play {name}: {message}", { name, message }));
      }),
      on<{ location: string; position: number }>("player://failed-checkpoint", ({ location, position }) => {
        if (fallback?.location !== location || !fallback.carry || current(get().queue) !== location) return;
        const { choices, carry, direct } = fallback;
        fallback = undefined;
        void recover(location, position, choices, carry, direct);
      }),
      on<{ reason: string; location: string; cast?: CastTarget }>(PLAYER_ENDED_EVENT, ({ reason, location, cast }) => {
        intros.ended(location);
        libraryLanguages.clear();
        if (reason === "eof" && location.startsWith("kinora-stream://")) window.dispatchEvent(new Event("kinora:episode-ended"));
        if (offline?.location === location) {
          const { id } = offline;
          offline = undefined;
          if (reason === "eof") void cleanupFinished(id, location).catch((e) => toast.error((e as Error).message));
        }
        const { episode, queue, audioReview } = get();
        if (audioReview?.location === location) audioReview.choose();
        const previous = last?.location === location ? last : undefined;
        last = undefined;
        remembered = undefined;
        if (!episode || episode.location !== location) return;
        // Consume once, even if the player sends another end notification.
        set({ episode: null });
        if (reason === "eof" && canAdvance(queue, location)) void advance(episode, cast, previous && nextTracks(previous));
        else cancelPreload();
      }),
      on<QueueView>(QUEUE_EVENT, (queue) => {
        const { episode, upcoming, audioReview } = get();
        if (audioReview && current(queue) !== audioReview.location) audioReview.choose();
        const openingNext = upcoming?.location && current(queue) === upcoming.location;
        if (pending && !openingNext && !(pending.to && pending.to === current(queue)) && !canAdvance(queue, pending.from)) cancelAutoplay();
        if (upcoming?.failed && current(queue) !== current(get().queue)) cancelAutoplay();
        if (preload && !canAdvance(queue, preload.episode.location)) cancelPreload();
        if (episode && current(queue) !== episode.location) set({ episode: null });
        if (current(queue) !== current(get().queue)) {
          if (fallback?.location !== current(queue)) fallback = undefined;
          set({ cloudFailure: undefined, playingCloudKey: undefined });
        }
        set({ queue });
        libraryLanguages.observe(get());
      }),
    ]);
    return () => {
      window.removeEventListener("kinora-preload-policy", cancelPreload);
      libraryLanguages.clear();
      offs.forEach((off) => off());
      manual?.abort();
      cancelAutoplay();
    };
  },

  open: async (location, resume = true) => {
    try {
      const result = await backend.playerOpen(location, resume);
      if (result.start > 1) toast.info(resumingAt(result.start));
      return true;
    } catch (e) {
      toast.error((e as Error).message);
      return false;
    }
  },

  playItem: async (id, resume = true) => {
    try {
      const { queue, snapshot } = get();
      const previous = queue?.current != null ? queue.entries[queue.current] : null;
      const sameShow = previous?.kind === "episode" && previous.itemId !== id &&
        queue?.entries.some((e) => e.itemId === id && e.kind === "episode") &&
        snapshot?.location === previous.location && isActive(snapshot);
      const carry = sameShow ? nextTracks(snapshot, libraryLanguages.resolved(previous.location)) : undefined;
      const cast = sameShow && snapshot.castDevice && snapshot.castDevice === receiver?.name ? receiver : undefined;
      cancelAutoplay();
      manual?.abort();
      const owner = cast || carry?.audio || carry?.subtitle !== undefined ? new AbortController() : undefined;
      manual = owner;
      const result = owner ? await backend.playItem(id, resume, true) : await backend.playItem(id, resume);
      if (owner && !owner.signal.aborted) {
        await get().refresh();
        if (!owner.signal.aborted && current(get().queue) === result.location) {
          // A custom playlist may also contain episodes from other shows.
          const related = get().queue?.entries.some((e) => e.itemId === previous?.itemId);
          if (related) startManual(owner, result.location, result.start, carry, cast);
          else await backend.player({ type: "play" });
        }
      }
      if (result.start > 1) toast.info(resumingAt(result.start));
      return true;
    } catch (e) {
      toast.error((e as Error).message);
      return false;
    }
  },

  playItems: async (ids, start = 0) => {
    try {
      await backend.playItems(ids, start);
      return true;
    } catch (e) {
      toast.error((e as Error).message);
      return false;
    }
  },

  playPlaylist: async (id, start = 0) => {
    try {
      await backend.playPlaylist(id, start);
      return true;
    } catch (e) {
      toast.error((e as Error).message);
      return false;
    }
  },

  send: async (command) => {
    if (command.type === "stop") {
      manual?.abort();
      cancelAutoplay();
    }
    try {
      const { snapshot } = get();
      await backend.player(command);
      if (snapshot) {
        rememberTrack(snapshot, command);
        libraryLanguages.remember(snapshot, command);
      }
    } catch (e) {
      toast.error((e as Error).message);
    }
  },

  queueCommand: async (command) => {
    try {
      set({ queue: await backend.queue(command) });
    } catch (e) {
      toast.error((e as Error).message);
    }
  },

  enqueue: async (ids, next) => {
    try {
      const n = await backend.queueAdd(ids, next);
      toast.success(next ? tn(n, "{n} item will play next", "{n} items will play next") : tn(n, "{n} item added to the queue", "{n} items added to the queue"));
    } catch (e) {
      toast.error((e as Error).message);
    }
  },

  previous: async () => {
    const { snapshot, queue } = get();
    if ((snapshot?.position ?? 0) > 3 || !queue?.hasPrevious) await get().send({ type: "seek_to", seconds: 0 });
    else await get().queueCommand({ type: "previous" });
  },
}));

/** True while a file is loaded (playing or paused). */
export const isActive = (s: PlaybackSnapshot | null): s is PlaybackSnapshot => !!s && !s.idle && !!s.location;

function withPlayingLanguage(episode: EpisodeContext, s: PlaybackSnapshot | null) {
  if (!s || s.idle || s.location !== episode.location) return episode;
  const audioLanguage = playingLanguage(s);
  return audioLanguage && audioLanguage !== episode.audioLanguage ? { ...episode, audioLanguage } : episode;
}

function current(queue: QueueView | null) {
  return queue?.current != null ? queue.entries[queue.current]?.location : undefined;
}

function canAdvance(queue: QueueView | null, location: string) {
  return current(queue) === location && queue?.repeat === "off" && !queue.hasNext
    && useSettings.getState().settings?.playback.autoplay_stream_episodes !== false;
}

let pending: { from: string; to?: string; controller: AbortController } | null = null;

// This job holds only a source lookup and a cancellable read. It must not
// change the player, queue, visible "Next episode" state or viewing history.
let preload: {
  casting: boolean;
  warming?: boolean;
  mediaAllowed: () => boolean;
  episode: EpisodeContext;
  controller: AbortController;
  lookup: Promise<Awaited<ReturnType<typeof resolveNextEpisode>> | undefined>;
} | null = null;

function cancelPreload() {
  preload?.controller.abort();
  preload = null;
}

// A replay may only have a catalogue ID. Share the existing preparation
// without starting another lookup or exposing its playable links to the UI.
export async function preparedMetadata(location: string) {
  const task = preload;
  if (task?.episode.location !== location) return;
  const result = await task.lookup;
  if (preload === task && !task.controller.signal.aborted) return result?.choices[0]?.meta;
}

function warmEpisode(task: NonNullable<typeof preload>, remaining: number) {
  // Native validation holds a single initial response for up to seven seconds.
  // Never start an unbounded HTTP request against a mobile data allowance.
  if (remaining > 5 || task.warming) return;
  task.warming = true;
  void task.lookup.then(async next => {
    const first = next?.choices[0];
    const { signal } = task.controller;
    if (!first || preload !== task || signal.aborted || !task.mediaAllowed()) return;
    if (isAndroid() && !(await backend.preloadWifi())) return;
    if (preload !== task || signal.aborted) return;
    const { location, source, filename, stremio } = first;
    const key = parseStreamLocation(location);
    if (!key?.episode) return;
    if (stremio?.cached) {
      await backend.preloadEpisode(location, { kind: "addon", replay: stremio }, signal);
    } else if (first.viaDebrid && source.startsWith("magnet:?")) {
      await backend.preloadEpisode(location, { kind: "existing", torrent: { source, filename, ...key.episode } }, signal);
    } else if (!stremio && first.kind === "direct" && /^https:\/\/[^?#]+\.(mp4|mkv|webm|m4v)$/i.test(source)) {
      await backend.preloadEpisode(location, { kind: "direct", url: source }, signal);
    }
  }).catch(() => { /* An ordinary foreground open remains available. */ });
}

function prepareNext(episode: EpisodeContext, queue: QueueView | null, s: PlaybackSnapshot) {
  const remaining = (s.duration ?? 0) - s.position;
  // mpv can report the final timestamp just before the separate EOF event.
  if (s.location === episode.location && s.duration && remaining <= 0) {
    if (preload && preload.episode !== episode) cancelPreload();
    return;
  }
  if (!s.duration || remaining > Math.min(90, s.duration * 0.2)
      || s.idle || s.paused || s.buffering || s.location !== episode.location
      || !useSettings.getState().settings?.playback.preload_stream_episodes
      || !canAdvance(queue, episode.location)) {
    cancelPreload();
    return;
  }
  // Give the current stream priority. A small remaining buffer is fine if
  // it already reaches the end of the episode.
  const casting = !!s.castDevice;
  if (preload && casting !== preload.casting) cancelPreload();
  const reserve = casting ? (preload?.episode === episode ? 10 : 20) : (preload?.episode === episode ? 8 : 15);
  // The standard receiver does not expose a buffer on direct MP4.
  // It can still resolve the next title without starting another reader.
  const metadataOnly = casting && s.cacheSeconds == null;
  if (!metadataOnly && (s.cacheSeconds == null || !Number.isFinite(s.cacheSeconds) || s.cacheSeconds + 1 < Math.min(reserve, remaining))) {
    cancelPreload();
    return;
  }
  if (preload?.episode === episode) {
    if (!metadataOnly) warmEpisode(preload, remaining);
    return;
  }
  cancelPreload();
  const controller = new AbortController();
  const { signal } = controller;
  let mobile: ReturnType<typeof mobileBudget> | undefined;
  const lookup = (async () => {
    if (isAndroid()) {
      const wifi = await backend.preloadWifi().catch(() => false);
      signal.throwIfAborted();
      if (!wifi) {
        mobile = mobileBudget();
        if (mobile === "off") return undefined;
      }
      // A connection switch invalidates any work authorised on Wi-Fi.
      // Never queue more bridge calls behind a slow Android network query.
      let checking = false;
      const monitor = setInterval(() => {
        if (checking) return;
        checking = true;
        void backend.preloadWifi().then((connected) => {
          if (connected !== wifi && preload?.controller === controller) cancelPreload();
        }).catch(() => { if (preload?.controller === controller) cancelPreload(); })
          .finally(() => { checking = false; });
      }, 1500);
      signal.addEventListener("abort", () => clearInterval(monitor), { once: true });
    }
    return resolveNextEpisode(episode, signal);
  })().catch(() => undefined);
  preload = { episode, controller, lookup, casting, mediaAllowed: () => !mobile && !metadataOnly };
  if (!metadataOnly) warmEpisode(preload, remaining);
  void lookup.then((next) => {
    const first = next?.choices[0];
    // Never initiate P2P on behalf of an HTTPS or Real-Debrid viewer.
    if (signal.aborted || preload?.controller !== controller || metadataOnly || !episode.torrent || episode.viaDebrid || episode.automatic
        || !first?.torrent || first.viaDebrid) return;
    const key = parseStreamLocation(first.location);
    if (!key?.episode) return;
    if (mobile === "metadata" || mobile === "off") return;
    const request = { source: first.source, filename: first.filename, ...key.episode };
    return mobile ? backend.preloadStreamTorrent(request, signal, Number(mobile))
      : backend.preloadStreamTorrent(request, signal);
  }).catch(() => { /* Normal playback retries at EOF. */ });
}

export function cancelAutoplay() {
  fallback = undefined;
  cancelPreload();
  pending?.controller.abort();
  pending = null;
  if (usePlayer.getState().upcoming) usePlayer.setState({ upcoming: null });
}

// Some backends return from open before mpv publishes its tracks.
function applySeriesTracks(location: string, start: number) {
  function ready({ snapshot: s, queue }: PlayerStore) {
    if (current(queue) !== location) return true;
    if (!s || s.location !== location || s.idle || !s.tracks.length || s.buffering || s.checkingResume || s.resumeReview) return false;
    if (!s.castDevice) {
      if (start > 0 && !s.tracks.some((track) => track.kind === "audio")) return false;
      // The secondary language requires its primary to be selected first.
      void (async () => {
        for (const command of seriesTracks(s, start)) {
          if (current(usePlayer.getState().queue) !== location) return;
          await backend.player(command);
        }
      })().catch(() => { /* Keep the native default. */ });
    }
    return true;
  }
  if (ready(usePlayer.getState())) return;
  const unsubscribe = usePlayer.subscribe((state) => {
    if (ready(state)) {
      clearTimeout(timeout);
      unsubscribe();
    }
  });
  const timeout = setTimeout(unsubscribe, 30_000);
}

// Navigation away from Streams aborts its network request, even on a
// successful open. Own the track decision separately until playback starts.
let manual: AbortController | undefined;
function startManual(controller: AbortController, location: string, start: number, carry?: TrackPreferences, cast?: CastTarget) {
  void startPrepared(location, start, controller.signal, { carry, cast }).catch((e) => {
    if (!controller.signal.aborted) toast.error((e as Error).message);
  }).finally(() => { if (manual === controller) manual = undefined; });
}

function episodeHandoff(location: string) {
  const { snapshot } = usePlayer.getState();
  if (!isActive(snapshot) || !snapshot.location || !parseStreamLocation(location)?.episode
    || snapshot.location.replace(/\/\d+\/\d+$/, "") !== location.replace(/\/\d+\/\d+$/, "")) return {};
  const cast = snapshot.castDevice && snapshot.castDevice === receiver?.name ? receiver : undefined;
  const carry = (!snapshot.paused || snapshot.position > 0) && !snapshot.checkingResume && !snapshot.resumeReview
    ? snapshot.location === location ? playingTracks(snapshot) : nextTracks(snapshot) : undefined;
  return { cast, carry };
}

export async function playLocalCut(location: string, fileId: number, title: string) {
  cancelAutoplay();
  manual?.abort();
  offline = undefined;
  const result = await backend.playCatalogueVersion(location, fileId, title);
  const player = usePlayer.getState();
  await player.refresh();
  if (current(usePlayer.getState().queue) === result.location) {
    usePlayer.setState({ episode: null, cloudFailure: undefined, playingCloudKey: undefined });
    applySeriesTracks(result.location, result.start);
  }
}

/** Offline copies use the same catalogue key but must never trigger online autoplay. */
export async function playDownloaded(id: number, location?: string | null) {
  cancelAutoplay();
  manual?.abort();
  const handoff = location ? episodeHandoff(location) : {};
  const saved = location ? offlineTracks(id, location) : undefined;
  const carry = saved ? {
    audio: saved.audio === undefined ? handoff.carry?.audio : saved.audio,
    subtitle: saved.subtitle === undefined ? handoff.carry?.subtitle : saved.subtitle,
    audioDelay: saved.audioDelay ?? handoff.carry?.audioDelay,
    subtitleDelay: saved.subtitleDelay ?? handoff.carry?.subtitleDelay,
  } : handoff.carry;
  const guarded = location && (handoff.cast || carry?.audio || carry?.subtitle !== undefined || needsTrackCheck(location));
  const owner = guarded ? new AbortController() : undefined;
  manual = owner;
  const result = guarded ? await backend.playDownload(id, true) : await backend.playDownload(id);
  await usePlayer.getState().refresh();
  if (owner?.signal.aborted || current(usePlayer.getState().queue) !== result.location) return;
  usePlayer.setState({ episode: null, cloudFailure: undefined, playingCloudKey: undefined });
  offline = location && location === result.location ? { id, location } : undefined;
  if (owner) startManual(owner, result.location, result.start, carry, handoff.cast);
  else if (parseStreamLocation(result.location)) applySeriesTracks(result.location, result.start);
}

/** All episode starts, including those from saved sources, arm the same end handler. */
let fallback: { location: string; choices: Selection[]; carry?: TrackPreferences; direct?: string } | undefined;

export function replacements(selection: Selection, alternatives: Selection[]) {
  if (!selection.automatic || !playPreferences().retry) return [];
  const episode = parseStreamLocation(selection.location)?.episode;
  const cut = edition(selection.edition ?? selection.filename);
  return alternatives.filter(candidate => candidate.automatic && candidate.location === selection.location
    && (!episode || safeEpisodeFile(candidate.filename, candidate.source, candidate.title, episode))
    && edition(candidate.edition ?? candidate.filename) === cut
    && (candidate.kind !== "torrent" || candidate.viaDebrid)
    && (candidate.viaDebrid || candidate.stremio?.cached || (playPreferences().delivery !== "cloudOnly"
      && candidate.kind === "direct" && candidate.source.startsWith("https://")))
    && (cloudSourceKey(candidate) ?? candidate.source) !== (cloudSourceKey(selection) ?? selection.source)
  ).slice(0, 2);
}

async function recover(location: string, position: number, choices: Selection[], carry: TrackPreferences, direct?: string) {
  cancelAutoplay();
  const controller = new AbortController();
  const { signal } = controller;
  pending = { controller, from: location, to: location };
  try {
    // A generic decoder failure is not evidence that an HTTPS URL expired.
    if (direct) {
      const dead = await backend.checkPlaySource(direct).then(() => false,
        e => e instanceof Error && e.message === "addon_source");
      if (signal.aborted) return;
      if (!dead) {
        toast.error(t("Choose another source"));
        return;
      }
    }
    toast.info(t("Trying another matching source…"));
    for (const choice of choices) {
      if (signal.aborted || current(usePlayer.getState().queue) !== location || !playPreferences().retry) return;
      try {
        const opened = await playCatalogueStream(choice, signal, undefined, true);
        if (!opened || signal.aborted) return;
        if (Math.abs(opened.start - position) > 1) throw new Error(t("Choose another source"));
        const outcome = await startPrepared(location, opened.start, signal, { carry, recovering: true });
        if (outcome !== "mismatch" || signal.aborted) return;
        // Never start a mismatched dub or reuse its tracks for a new file.
        await backend.player({ type: "stop" });
        if (!await waitForPlayer(location, signal, s => s.snapshot?.location !== location, 3000)) break;
      } catch (e) {
        if (!(e instanceof UnavailableSource)) {
          if (!signal.aborted) toast.error((e as Error).message);
          return;
        }
      }
    }
    if (!signal.aborted) {
      usePlayer.setState({ cloudFailure: { location } });
      toast.error(t("No matching source could start. Choose a source manually."));
    }
  } finally {
    if (pending?.controller === controller) pending = null;
  }
}

export async function playCatalogueStream(selection: Selection, signal: AbortSignal, previous?: string, startPaused = false, alternatives: Selection[] = []) {
  if (pending?.controller.signal !== signal) cancelAutoplay();
  manual?.abort();
  const currentFile = usePlayer.getState().snapshot;
  const handoff = startPaused ? {} : episodeHandoff(selection.location);
  const cast = handoff.cast;
  const previousTracks = handoff.carry ?? (!startPaused && isActive(currentFile) && currentFile.location === selection.location
    && (!currentFile.paused || currentFile.position > 0) && !currentFile.checkingResume && !currentFile.resumeReview
    ? playingTracks(currentFile) : undefined);
  if (previousTracks && currentFile?.location === selection.location) previousTracks.sameEpisode = true;
  const carry = selection.spokenLanguage
    ? { ...previousTracks, requestedAudio: selection.spokenLanguage } : previousTracks;
  const guarded = !startPaused && !!(cast || carry?.requestedAudio || carry?.audio || carry?.subtitle !== undefined || needsTrackCheck(selection.location));
  const owner = guarded ? new AbortController() : undefined;
  manual = owner;
  const result = await openCatalogueStream(selection, signal, previous, startPaused || guarded);
  if (!result) return;
  await usePlayer.getState().refresh();
  const { location, baseUrl, meta, year, quality, kind, container, codecs, viaDebrid, stremio, addonId } = selection;
  const filename = result.filename || selection.filename;
  // On Android the new video can unmount Streams before open returns.
  // Only a newer open or an explicit stop may cancel a loaded paused file.
  const accepted = owner ? !owner.signal.aborted : !signal.aborted;
  if (accepted && current(usePlayer.getState().queue) === location) {
    offline = undefined;
    const choices = replacements(selection, alternatives);
    const direct = kind === "direct" && !stremio ? selection.source : undefined;
    fallback = choices.length ? { location, choices, direct } : undefined;
    learn = viaDebrid || stremio?.cached || kind === "direct"
      ? learnOnProgress(location, { quality, filename, container }, !!(viaDebrid || stremio?.cached), result.start)
      : undefined;
    const series = parseStreamLocation(location)?.episode;
    if (owner) startManual(owner, location, result.start, carry, cast);
    else if (!startPaused) applySeriesTracks(location, result.start);
    usePlayer.setState({
      playingCloudKey: viaDebrid || stremio?.cached ? cloudSourceKey(selection) : undefined,
      cloudFailure: undefined,
      episode: series ? withPlayingLanguage({
        location, baseUrl, meta, year, quality, kind, filename, container, codecs, viaDebrid, stremio, addonId,
        torrent: selection.torrent, automatic: selection.automatic,
      }, usePlayer.getState().snapshot) : null,
      upcoming: null,
    });
  }
  return result;
}

// Opening a stream returns before mpv necessarily knows the tracks. Keep the
// next file paused until the selection has also reached the Cast snapshot.
function waitForPlayer(location: string, signal: AbortSignal, ready: (state: PlayerStore) => boolean, timeout = 20_000) {
  return new Promise<PlayerStore | undefined>((resolve) => {
    const finish = (state?: PlayerStore) => {
      clearTimeout(timer);
      unsubscribe();
      signal.removeEventListener("abort", cancel);
      resolve(state);
    };
    const cancel = () => finish();
    const check = (state: PlayerStore) => {
      if (signal.aborted || current(state.queue) !== location) return cancel();
      if (ready(state)) finish(state);
    };
    const timer = timeout > 0 ? setTimeout(cancel, timeout) : undefined;
    const unsubscribe = usePlayer.subscribe(check);
    signal.addEventListener("abort", cancel, { once: true });
    check(usePlayer.getState());
  });
}

/** A new external track may appear in the subscriber just after the
 * native download command returns. Resolve its language on this file only. */
export async function rememberExternal(before: PlaybackSnapshot, secondary: boolean) {
  if (!before.location) return;
  const selected = (s: PlaybackSnapshot) => secondary ? s.secondarySubtitleTrack : s.subtitleTrack;
  const ready = await waitForPlayer(before.location, new AbortController().signal, ({ snapshot: s }) =>
    !!s && s.location === before.location && !s.idle && selected(s) != null && selected(s) !== selected(before)
    && s.tracks.some(t => t.kind === "subtitle" && t.external && t.id === selected(s)), 2000);
  const current = ready?.snapshot;
  if (!current) return;
  const command: PlayerCommand = { type: secondary ? "set_secondary_subtitle_track" : "set_subtitle_track", id: selected(current)! };
  rememberTrack(current, command);
  libraryLanguages.remember(current, command);
}

function askTrack(location: string, language: string, signal: AbortSignal, subtitle = false) {
  return new Promise<number | null | undefined>((resolve) => {
    const cancel = () => choose();
    const choose = (id?: number | null) => {
      signal.removeEventListener("abort", cancel);
      if (usePlayer.getState().audioReview?.choose === choose) usePlayer.setState({ audioReview: undefined });
      resolve(id);
    };
    signal.addEventListener("abort", cancel, { once: true });
    usePlayer.getState().audioReview?.choose();
    usePlayer.setState({ audioReview: { location, language, choose, subtitle } });
  });
}

function trackApplied(s: PlaybackSnapshot, command: PlayerCommand) {
  switch (command.type) {
    case "set_audio_track": return s.audioTrack === command.id;
    case "set_subtitle_track": return s.subtitleTrack === command.id;
    case "set_secondary_subtitle_track": return s.secondarySubtitleTrack === command.id;
    case "set_audio_delay": return Math.abs(s.audioDelay - command.seconds) < 0.001;
    case "set_subtitle_delay": return Math.abs(s.subtitleDelay - command.seconds) < 0.001;
    default: return true;
  }
}

async function startPrepared(location: string, start: number, signal: AbortSignal,
  { language, cast, carry, retry, recovering }: {
    recovering?: boolean; language?: string; cast?: CastTarget; carry?: TrackPreferences; retry?: boolean;
  }) {
  const ready = ({ snapshot: s }: PlayerStore) =>
    s?.location === location && !s.idle && !s.buffering && !s.checkingResume && !s.resumeReview
      && (!cast || s.hasVideo) && s.tracks.some((t) => t.kind === "audio");
  let loaded = await waitForPlayer(location, signal, (state) =>
    (state.snapshot?.location === location && !!state.snapshot.resumeReview) || ready(state));
  const active = () => {
    const { queue, snapshot } = usePlayer.getState();
    return !signal.aborted && current(queue) === location && snapshot?.location === location
      && !snapshot.idle && !snapshot.castDevice;
  };
  if (!active()) return;
  if (loaded?.snapshot?.resumeReview) {
    // The native player stays paused after a review for an autoplay load.
    // Wait for the decision before selecting a dub or handing off to Cast.
    const decision = await waitForPlayer(location, signal, ({ snapshot: s }) =>
      s?.location !== location || !s.resumeReview, 0);
    if (!decision || !active()) return;
    loaded = await waitForPlayer(location, signal, ready);
    if (!active()) return;
  }
  if (usePlayer.getState().snapshot?.checkingResume || usePlayer.getState().snapshot?.resumeReview) return;
  const snapshot = loaded?.snapshot;
  if (!snapshot) throw new Error(t("Could not read the audio tracks. Playback is paused."));
  const key = libraryLanguages.resolved(location);
  const wanted = preferredAudio(location, recovering ? 0 : start, language, carry, key);
  const saved = preferences(location, key);
  // A native resume checkpoint can have a different selection from the
  // series. Review only a choice being applied to the new file.
  const text = preferredSubtitle(saved, recovering ? 0 : start, carry);
  const textId = text && matchSubtitle(snapshot, text);
  const matched = text && snapshot.tracks.find(track => track.kind === "subtitle" && track.id === textId);
  const missingText = text && (!matched || trackChoice(matched)?.sdh !== text.sdh);
  if (missingText && (retry || recovering)) return "mismatch";
  let commands = seriesTracks(snapshot, recovering ? 0 : start, language, carry, key);
  let picked: PlayerCommand | undefined;
  if (wanted && !matchingAudio(snapshot, wanted.language, wanted.role)) {
    if (retry || recovering) return "mismatch";
    const id = await askTrack(location, wanted.language, signal);
    if (id == null || !active()) return;
    const current = usePlayer.getState().snapshot!;
    if (!current.tracks.some((track) => track.kind === "audio" && track.id === id)) return;
    picked = { type: "set_audio_track", id };
    commands.unshift(picked);
  }
  if (text && missingText) {
    const id = await askTrack(location, text.language, signal, true);
    if (id === undefined || !active()) return;
    if (id !== null && !usePlayer.getState().snapshot?.tracks.some(t => t.kind === "subtitle" && t.id === id)) return;
    // A one-off substitute must not erase the series preference or leave
    // the same track selected as primary and secondary.
    commands = commands.filter(c => c.type !== "set_subtitle_track" &&
      (c.type !== "set_secondary_subtitle_track" || (id !== null && c.id !== id)));
    commands.unshift({ type: "set_subtitle_track", id });
  }
  for (const command of commands) {
    if (!active()) return;
    await backend.player(command);
    if (command === picked) rememberTrack(snapshot, command, key);
  }
  if (!active()) return;
  if (cast) {
    // IPC completion means mpv accepted a command. Cast reads a separate
    // snapshot which may not have received the property changes yet.
    const selected = await waitForPlayer(location, signal, ({ snapshot: s }) =>
      s?.location === location && !s.buffering && commands.every((c) => trackApplied(s, c)), 4000);
    if (!active()) return;
    if (!selected) throw new Error(t("Could not confirm audio and subtitles before casting."));
    const { quality, ...target } = cast;
    const options = await receiverOptions(selected.snapshot ?? snapshot);
    if (!active()) return;
    const health = beginHealth("cast");
    try {
      await backend.castStart({ ...target, ...options }, location, quality, true);
      castMilestone("accepted");
    } catch (error) {
      health?.fail(error);
      throw error;
    }
  } else {
    await backend.player({ type: "play" });
  }
}

async function advance(episode: EpisodeContext, cast?: CastTarget, carry?: TrackPreferences) {
  const clickedAt = playTimestamp();
  const prepared = preload?.episode === episode ? preload : null;
  if (prepared) preload = null;
  cancelAutoplay();
  const controller = prepared?.controller ?? new AbortController();
  const { signal } = controller;
  pending = { from: episode.location, controller };
  usePlayer.setState({ upcoming: {} });
  try {
    const ready = prepared ? await prepared.lookup : undefined;
    if (signal.aborted) return;
    const next = ready === undefined || ready?.choices.length === 0
      ? await resolveNextEpisode(episode, signal) : ready;
    if (!next || signal.aborted) return;
    const { title, location, choices } = next;
    if (pending?.controller === controller) pending.to = location;
    usePlayer.setState({ upcoming: { title, location } });
    const language = nextAudioLanguage(episode, location);
    const paused = !!cast || !!language || needsTrackCheck(location)
      || carry?.subtitle !== undefined || !!carry?.audioDelay || !!carry?.subtitleDelay;
    // Keep the existing limit on attempts and avoid adding extra magnets
    // to the viewer's Real-Debrid account.
    let from = episode.location;
    let cloudFailure: CloudFailure | undefined;
    const attempts = choices.slice(0, episode.viaDebrid && !episode.automatic ? 1 : 3);
    for (const [index, choice] of attempts.entries()) {
      if (signal.aborted || !canAdvance(usePlayer.getState().queue, from)) return;
      let opened;
      try {
        opened = await playCatalogueStream({ ...choice, clickedAt, autoplay: true }, signal, undefined, paused, attempts.slice(index + 1));
      } catch (e) {
        if (e instanceof UnavailableCloudSource) cloudFailure = e.failure;
        if (episode.automatic && !(e instanceof UnavailableSource)) {
          if (!signal.aborted) toast.error((e as Error).message || t("Could not load the next episode."));
          break;
        }
        continue;
      }
      if (!opened || !paused || signal.aborted) return;
      try {
        const outcome = await startPrepared(location, opened.start, signal, {
          language, cast, carry, retry: index + 1 < attempts.length,
        });
        if (outcome !== "mismatch") return;
        from = location;
        if (index + 1 < attempts.length) {
          // Alternatives have the same catalogue URL. Wait for the old
          // file's end event so its tracks cannot be used for the next one.
          if (!usePlayer.getState().snapshot?.paused || signal.aborted) return;
          usePlayer.setState({ upcoming: { title, location } });
          await backend.player({ type: "stop" });
          const ended = await waitForPlayer(location, signal, (s) => !s.episode && s.snapshot?.location !== location, 3000);
          if (!ended) break;
        }
      } catch (e) {
        if (!signal.aborted && cast) usePlayer.setState({ castError: (e as Error).message || t("Could not resume casting.") });
        else if (!signal.aborted) toast.error(t("Could not load the next episode."));
        return;
      }
    }
    if (!signal.aborted) usePlayer.setState({ upcoming: { title, location, failed: true }, cloudFailure });
  } catch {
    if (!signal.aborted) toast.error(t("Could not load the next episode."));
  } finally {
    prepared?.controller.abort();
    if (pending?.controller === controller) {
      pending = null;
      if (!usePlayer.getState().upcoming?.failed) usePlayer.setState({ upcoming: null });
    }
  }
}
