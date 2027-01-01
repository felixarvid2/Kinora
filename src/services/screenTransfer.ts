import { profileKey } from "@/lib/profile";
import { t } from "@/i18n";
import { isAndroid, isTv } from "@/lib/device";
import type { PlaybackSnapshot, RemoteServer } from "@/types/api";
import { backend } from "./backend";
import { enabledFor } from "./catalogueSync";
import { matchingAudio } from "./episodeAudio";
import { choice, matchSubtitle, playingTracks, type TrackPreferences } from "./seriesTracks";
import { parseStreamLocation } from "./streamResume";

export const screenLabels = ["auto", "livingRoomTv", "bedroomTv", "phone", "laptop", "desktop", "off"] as const;
type Label = typeof screenLabels[number];
type Device = "android" | "androidTv" | "linux" | Exclude<Label, "auto" | "off">;

export function deviceName(device: Device | Label) {
  switch (device) {
    case "androidTv": return t("Android TV");
    case "android": return t("Android phone");
    case "linux": return t("Linux computer");
    case "livingRoomTv": return t("Living room TV");
    case "bedroomTv": return t("Bedroom TV");
    case "phone": return t("My phone");
    case "laptop": return t("Laptop");
    case "off": return t("Do not receive transfers");
    case "auto": return t("Automatic");
    default: return t("Computer");
  }
}

function labelKey(server: RemoteServer) {
  return profileKey("kinora.screen." + server.id + "." + server.createdAt);
}
export function screenLabel(server: RemoteServer): Label {
  const saved = localStorage.getItem(labelKey(server));
  return screenLabels.find(label => label === saved) ?? "auto";
}
export function saveScreenLabel(server: RemoteServer, value: Label) {
  localStorage.setItem(labelKey(server), value);
  void poll(server, false).catch(() => {});
}
export type Screen = { ticket: string; device: Device; catalogue: boolean };
type Choice = NonNullable<TrackPreferences["audio"]>;
export type Media = {
  catalogue?: string | null; item?: number | null; edition: number;
  positionMs: number; durationMs: number; paused: boolean;
  audio: Choice | null; subtitle: Choice | null; secondary: Choice | null;
  audioDelayMs: number; subtitleDelayMs: number;
};
export type Transfer = {
  id: string; device: Device; media: Media;
  phase: "offered" | "ready" | "committed" | "taken" | "finished" | "cancelled";
};
export type Request =
  | { action: "poll"; device: Device; available: boolean; catalogue: boolean }
  | { action: "offer"; target: string; media: Media }
  | { action: "commit"; id: string; positionMs: number; paused: boolean }
  | { action: "ready" | "status" | "take" | "finish" | "cancel"; id: string };
export type Reply = Transfer | { screens: Screen[]; incoming: Transfer | null } | null;

export function identity(server: RemoteServer, location: string) {
  const match = /^(https?:\/\/.+)\/api\/items\/([1-9]\d*)\/stream$/.exec(location);
  if (match?.[1] === server.url) return { item: Number(match[2]) };
  const key = parseStreamLocation(location);
  if (enabledFor(server) && key?.provider === "org.kinora.open-streams" &&
    /^(tt\d{5,12}|ia:[\w.-]{1,100})$/.test(key.itemId)) return { catalogue: location };
}

export function localLocation(server: RemoteServer, media: Media) {
  const location = media.catalogue ?? server.url + "/api/items/" + media.item + "/stream";
  const key = identity(server, location);
  if (!key || key.item !== (media.item ?? undefined) || key.catalogue !== (media.catalogue ?? undefined)) throw new Error("identity");
  return location;
}

function active(signal?: AbortSignal) {
  signal?.throwIfAborted();
  if (window.__KINORA_LOCKED__ || document.hidden) throw new Error("inactive");
}

const unsupportedUntil = new Map<string, number>();
export async function poll(server: RemoteServer, available: boolean) {
  active();
  const label = screenLabel(server);
  if (available && (label === "off" || Date.now() < (unsupportedUntil.get(labelKey(server)) ?? 0))) return null;
  const device = label !== "off" && label !== "auto" ? label : isTv() ? "androidTv" : isAndroid() ? "android" : navigator.userAgent.includes("Linux") ? "linux" : "desktop";
  const result = await backend.screenExchange(server, { action: "poll", device, available, catalogue: enabledFor(server) });
  if (!result) unsupportedUntil.set(labelKey(server), Date.now() + 300000);
  else unsupportedUntil.delete(labelKey(server));
  return result && "screens" in result ? result : null;
}

type Port = Pick<typeof backend, "screenExchange" | "screenStage" | "player" | "playerState">;
const delay = (ms: number) => new Promise(resolve => setTimeout(resolve, ms));
function ms(seconds: number) { return Math.round(seconds * 1000); }

function describe(server: RemoteServer, location: string, s: PlaybackSnapshot | null, edition: number): Media {
  const key = identity(server, location);
  if (!key || !s || s.location !== location || s.castDevice || s.idle || !s.duration || s.resumeReview || s.checkingResume) throw new Error("changed");
  const { audio, subtitle, secondary } = playingTracks(s);
  if ((s.audioTrack != null && !audio) || (s.subtitleTrack != null && !subtitle)
    || (s.secondarySubtitleTrack != null && !secondary)) throw new Error("language");
  return {
    ...key, edition, durationMs: ms(s.duration), positionMs: ms(s.position), paused: s.paused,
    audio: audio ?? null, subtitle: subtitle ?? null, secondary: secondary ?? null,
    audioDelayMs: ms(s.audioDelay), subtitleDelayMs: ms(s.subtitleDelay),
  };
}

async function waitPlayer(port: Port, signal: AbortSignal, location: string, ready: (s: PlaybackSnapshot) => boolean | Promise<boolean>, timeout = 12000) {
  const until = Date.now() + timeout;
  do {
    active(signal);
    const s = await port.playerState();
    if (s && !s.idle && (s.location !== location || s.castDevice || s.resumeReview)) throw new Error("changed");
    if (s && !s.idle && s.paused && !s.buffering && !s.checkingResume && await ready(s)) return s;
    await delay(100);
  } while (Date.now() < until);
  throw new Error("timeout");
}

async function exchange(port: Port, server: RemoteServer, request: Request) {
  const reply = await port.screenExchange(server, request);
  if (!reply || !("phase" in reply) || ("id" in request && reply.id !== request.id)) throw new Error("expired");
  return reply;
}

class Declined extends Error {}

async function waitPhase(port: Port, server: RemoteServer, id: string, signal: AbortSignal, phases: Transfer["phase"][], timeout: number) {
  const until = Date.now() + timeout;
  do {
    active(signal);
    const result = await exchange(port, server, { action: "status", id });
    active(signal);
    if (result.phase === "cancelled") throw new Declined("cancelled");
    if (phases.includes(result.phase)) return result;
    await delay(500);
  } while (Date.now() < until);
  throw new Error("timeout");
}

// Only the origin can commit. A lost reply after commit is ambiguous, so
// never restart here without a positive cancellation from the server.
export async function sendScreen(server: RemoteServer, location: string, target: string, signal: AbortSignal, port: Port = backend) {
  active(signal);
  const media = describe(server, location, await port.playerState(), await port.screenStage(location, "inspect"));
  const { id } = await exchange(port, server, { action: "offer", target, media });
  let resume = false, held = false, committed = false;
  try {
    await waitPhase(port, server, id, signal, ["ready"], 90000);
    const current = describe(server, location, await port.playerState(), await port.screenStage(location, "inspect"));
    resume = !current.paused;
    if (resume) await port.player({ type: "pause" });
    await waitPlayer(port, signal, location, () => true, 4000);
    const edition = await port.screenStage(location, "hold", id);
    held = true;
    const point = describe(server, location, await port.playerState(), edition);
    if (!point.paused) throw new Error("changed");
    if (JSON.stringify({ ...point, positionMs: media.positionMs, paused: media.paused }) !== JSON.stringify(media)) throw new Error("changed");
    active(signal);
    committed = true;
    await exchange(port, server, { action: "commit", id, positionMs: point.positionMs, paused: !resume });
    await waitPhase(port, server, id, signal, ["finished"], 20000);
    await port.screenStage(location, "complete", id);
  } catch (e) {
    const cancelled = await exchange(port, server, { action: "cancel", id }).catch(() => null);
    if (held) await port.screenStage(location, "release", id);
    if (committed && cancelled?.phase !== "cancelled" && !(e instanceof Declined)) throw new Error("uncertain");
    if (resume && (await port.playerState())?.location === location) await port.player({ type: "play" });
    throw e;
  }
}

async function applyTracks(port: Port, s: PlaybackSnapshot, media: Media) {
  const a = media.audio;
  const track = a && matchingAudio(s, a.language, a.role ?? "main", a.dubbed);
  if (track && a?.dubbed && !choice(track)?.dubbed) throw new Error("language");
  const audio = track?.id ?? null;
  const select = (wanted: Choice | null, exclude?: number) => {
    if (!wanted) return null;
    const tracks = s.tracks.filter(t => t.kind === "subtitle" && choice(t)?.sdh === wanted.sdh);
    return matchSubtitle({ ...s, tracks }, wanted, exclude);
  };
  const sub = select(media.subtitle);
  const second = select(media.secondary, sub ?? undefined);
  if ((a && audio == null) || (media.subtitle && sub == null) || (media.secondary && second == null)) throw new Error("language");
  if (s.audioTrack !== audio) await port.player({ type: "set_audio_track", id: audio ?? null });
  if (s.secondarySubtitleTrack != null && s.secondarySubtitleTrack !== second) await port.player({ type: "set_secondary_subtitle_track", id: null });
  if (s.subtitleTrack !== sub) await port.player({ type: "set_subtitle_track", id: sub });
  if (second != null) await port.player({ type: "set_secondary_subtitle_track", id: second });
  if (ms(s.audioDelay) !== media.audioDelayMs) await port.player({ type: "set_audio_delay", seconds: media.audioDelayMs / 1000 });
  if (ms(s.subtitleDelay) !== media.subtitleDelayMs) await port.player({ type: "set_subtitle_delay", seconds: media.subtitleDelayMs / 1000 });
  return (v: PlaybackSnapshot) => v.audioTrack === audio && v.subtitleTrack === sub && (v.secondarySubtitleTrack ?? null) === second
    && ms(v.audioDelay) === media.audioDelayMs && ms(v.subtitleDelay) === media.subtitleDelayMs;
}

export async function receiveScreen(server: RemoteServer, offer: Transfer, signal: AbortSignal,
  open: (location: string, media: Media, signal: AbortSignal) => Promise<void>, port: Port = backend) {
  const { id, media } = offer;
  const location = localLocation(server, media);
  if (screenLabel(server) === "off") throw new Error("disabled");
  active(signal);
  if ((await exchange(port, server, { action: "status", id })).phase !== "offered") throw new Error("expired");
  let prepared = false;
  try {
    active(signal);
    await port.screenStage(location, "prepare", id, media.positionMs / 1000);
    prepared = true;
    await open(location, media, signal);
    const decoded = async (v: PlaybackSnapshot) => !!v.duration && v.hasVideo && await port.screenStage(location, "frame", id) === 1;
    const s = await waitPlayer(port, signal, location, decoded, 30000);
    if (Math.abs(ms(s.duration!) - media.durationMs) >= 30000 || await port.screenStage(location, "check", id) !== media.edition) throw new Error("edition");
    const matches = await applyTracks(port, s, media);
    await waitPlayer(port, signal, location, matches);
    active(signal);
    await exchange(port, server, { action: "ready", id });
    const final = await waitPhase(port, server, id, signal, ["committed"], 15000);
    const { positionMs, paused } = final.media;
    const preview = await port.playerState();
    if (!preview || preview.location !== location || !preview.paused) throw new Error("changed");
    if (Math.abs(ms(preview.position) - positionMs) > 250) {
      await port.player({ type: "seek_to", seconds: positionMs / 1000 });
    }
    await waitPlayer(port, signal, location, async v => matches(v) && Math.abs(ms(v.position) - positionMs) <= 1000 && await decoded(v));
    if (localLocation(server, final.media) !== location || await port.screenStage(location, "check", id) !== media.edition) throw new Error("changed");
    active(signal);
    const grant = await exchange(port, server, { action: "take", id });
    if (grant.phase !== "taken") throw new Error("expired");
    active(signal);
    await port.screenStage(location, "accept", id);
    prepared = false;
    if (!paused) await port.player({ type: "play" });
    await exchange(port, server, { action: "finish", id });
  } catch (e) {
    if (prepared) await port.screenStage(location, "discard", id).catch(() => {});
    await exchange(port, server, { action: "cancel", id }).catch(() => {});
    throw e;
  }
}
