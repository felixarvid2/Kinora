import { castProfiles, deliveryLabel, preferenceId, resetRoutes, selectReceiver, type Delivery } from "@/services/castDelivery";
import { profileKey } from "@/lib/profile";
import { useEffect, useRef, useState } from "react";
import { Cast, LoaderCircle, RefreshCw, Tv } from "lucide-react";
import { parseStreamLocation } from "@/services/streamResume";
import { backend, on } from "@/services/backend";
import { beginHealth, castMilestone } from "@/services/playbackHealth";
import { measureStartup, trackAttempt } from "@/services/startupTimes";
import { receiverOptions, rememberReceiver, usePlayer } from "@/stores/player";
import { trackLabel } from "@/lib/format";
import { pictureSubtitle } from "@/lib/subtitles";
import { t } from "@/i18n";
import { toast } from "@/stores/toasts";
import type { PlaybackSnapshot, RemoteServer } from "@/types/api";
import { FailureAdvice, PlaybackHealth } from "./PlaybackHealth";
import { Dialog } from "./Dialog";
import { Button, IconButton, Select, TextInput, Toggle } from "./ui";

type Quality = Parameters<typeof backend.castStart>[2];
const preference = profileKey("kinora.cast.quality");
function savedQuality(): Quality {
  try {
    const value = localStorage.getItem(preference);
    if (value === "original" || value === "1080p" || value === "720p") return value;
  } catch { /* Storage is optional. */ }
  return "auto";
}

function qualityLabel(value: Quality) {
  return value === "auto" ? t("Automatic") : value === "original" ? t("Original quality") : value;
}

type Device = Awaited<ReturnType<typeof backend.castDevices>>[number];

// The player switches views when a Cast session starts or ends. Keep the
// failure outside both views so it survives the switch and remains readable.
export function CastFailure() {
  const message = usePlayer((state) => state.castError);
  const location = usePlayer(state => state.castReturn);
  const local = usePlayer(state => state.snapshot);
  const [confirmed, setConfirmed] = useState(false);
  useEffect(() => setConfirmed(false), [message, location]);
  if (!message) return null;
  const dismiss = () => usePlayer.setState({ castError: null, castReturn: undefined });
  const canResume = location && local?.location === location && !local.castDevice && !local.idle && local.paused;
  const resume = () => {
    const { snapshot, send } = usePlayer.getState();
    if (!confirmed || !snapshot?.paused || snapshot.castDevice || snapshot.location !== location || snapshot.idle) return;
    dismiss();
    void send({ type: "play" });
  };
  return (
    <Dialog open title={t("Chromecast playback failed")} onClose={dismiss}
      footer={<Button onClick={dismiss}>{t("OK")}</Button>}>
      <p role="alert" className="break-words text-sm">{message}</p>
      <FailureAdvice error={message} showTimeline />
      {canResume && <div className="space-y-3">
        <Toggle label={t("I’ve checked that the TV has stopped")} checked={confirmed} onChange={setConfirmed} />
        <Button disabled={!confirmed} onClick={resume}>{t("Continue on this device")}</Button>
      </div>}
    </Dialog>
  );
}

export function CastQualityControl({ s }: { s: PlaybackSnapshot }) {
  const value = usePlayer(state => state.castQuality);
  const [busy, setBusy] = useState(false);
  if (!s.location || !value || s.castServer) return null;
  const change = async (quality: Quality) => {
    if (busy || !s.location || s.buffering) return;
    setBusy(true);
    try { await backend.castQuality(s.location, quality); }
    catch (e) { toast.error((e as Error).message); }
    finally { setBusy(false); }
  };
  return <label className="flex items-center gap-3 text-sm text-muted">
    {t("Cast quality")}
    <Select<Quality> label={t("Cast quality")} value={value}
      disabled={busy || s.buffering} onChange={quality => void change(quality)}
      options={[
        ...(value === "original" ? [{ value, label: t("Original quality") }] : []),
        { value: "auto", label: t("Automatic") },
        { value: "1080p", label: t("Convert to 1080p") },
        { value: "720p", label: t("Convert to 720p") },
      ]} />
  </label>;
}

export function CastButton({ s }: { s: PlaybackSnapshot }) {
  const [quality, setQuality] = useState<Quality>(savedQuality);
  const [open, setOpen] = useState(false);
  const [profiles, setProfiles] = useState(castProfiles);
  const [explicit, setExplicit] = useState(false);
  const [preview, setPreview] = useState<Delivery>();
  const [previewError, setPreviewError] = useState("");
  const [servers, setServers] = useState<RemoteServer[]>([]);
  const [streamKind, setStreamKind] = useState<"rd" | "torrent" | "library" | null>(null);
  const [selected, setSelected] = useState("");
  const [renew, setRenew] = useState(false);
  const [autoNext, setAutoNext] = useState(false);
  useEffect(() => { setRenew(false); setAutoNext(false); }, [open, selected, s.location, quality]);
  useEffect(() => {
    if (!open || !s.location) return;
    let active = true;
    setSelected("");
    setServers([]);
    setStreamKind(null);
    void backend.castStreamKind(s.location).then(async kind => {
      if (!kind || !active) return;
      const list = await backend.remoteServers();
      if (active) {
        setStreamKind(kind);
        setServers(list.filter(v => {
          if (kind === "rd") return v.url.startsWith("https://");
          if (kind === "library") {
            const prefix = v.url + "/api/items/";
            return s.location?.startsWith(prefix) && /^\d+\/stream$/.test(s.location.slice(prefix.length));
          }
          return true;
        }));
      }
    }).catch(() => { /* Keep device casting available while offline. */ });
    return () => { active = false; };
  }, [open, s.location]);
  const [devices, setDevices] = useState<Device[]>([]);
  const [address, setAddress] = useState("");
  const [searching, setSearching] = useState(false);
  const [connecting, setConnecting] = useState(false);
  const timing = useRef<ReturnType<typeof measureStartup> | null>(null);
  const preparing = useRef(false);
  const cancelled = useRef(false);
  const [phase, setPhase] = useState("connect");
  useEffect(() => {
    if (!open) return;
    const subscription = on<string>("cast-progress", (value) => {
      if (typeof value !== "string") return;
      if (["prepare-start", "remux-ready", "encode-ready"].includes(value)) return;
      timing.current?.(value);
      setPhase(value);
      if (value === "phone") toast.info(t("Server playback unavailable. Trying this device…"));
      if (value === "default-receiver") toast.info(t("Switching to the standard Chromecast receiver…"));
    });
    return () => { void subscription.then((unsubscribe) => unsubscribe()); };
  }, [open]);
  const [error, setError] = useState("");
  const audio = s.tracks.find((v) => v.kind === "audio" && v.id === s.audioTrack);
  const needsAudioMix = audio && (s.audioDelay !== 0 || s.tracks.find((v) => v.kind === "audio") !== audio);
  const track = s.tracks.find((v) => v.kind === "subtitle" && v.id === s.subtitleTrack);

  const picture = pictureSubtitle(track?.codec);
  const requiresPhone = !!audio?.external || Math.abs(s.audioDelay) > 10;
  const canOffload = quality === "auto" && !requiresPhone && !!streamKind && servers.length > 0;
  const rdEpisode = streamKind === "rd" && !!s.location && !!parseStreamLocation(s.location)?.episode;
  const server = canOffload ? servers.find(v => String(v.id) === selected) : undefined;
  const pictureProblem = !picture ? null : track?.external
    ? t("Choose an embedded picture track or a text subtitle to cast.")
    : Math.abs(s.subtitleDelay) > 10 ? t("Set the picture subtitle delay to 10 seconds or less.")
    : !server ? t("To cast picture subtitles, choose Automatic and play from Kinora Server 3.5 or later.") : null;

  const destination = server ? streamKind ?? undefined : undefined;
  useEffect(() => {
    if (!open || !s.location) return;
    let cancelled = false;
    setPreview(undefined);
    setPreviewError("");
    void backend.castPreview(s.location, quality, destination).then(
      result => { if (!cancelled) setPreview(result); },
      error => { if (!cancelled) setPreviewError((error as Error).message); },
    );
    return () => { cancelled = true; };
  }, [open, s.location, s.videoTrack, s.audioTrack, s.subtitleTrack, s.audioDelay, s.subtitleDelay, quality, destination]);

  const libraryRelay = quality === "auto" && s.location?.includes("/api/items/") && s.location.endsWith("/stream");
  const offerSaved = !libraryRelay && !server && !picture && !needsAudioMix &&
    profiles.some(p => p.quality !== "auto");
  const useSaved = offerSaved && !explicit && quality === "auto";
  function remembered(device: Pick<Device, "address" | "id">) {
    if (!useSaved) return;
    const saved = profiles.find(p => p.receiver === preferenceId(device))?.quality;
    // Do not silently force a raw LOAD on resume or extract every
    // embedded cue from a torrent before playback.
    if (saved === "original" && (s.position >= 1 || (track && !track.external))) return;
    return saved;
  }

  function savedLabel(device: Pick<Device, "address" | "id">) {
    const saved = remembered(device);
    if (!saved) return null;
    const route = saved === "auto" ? preview : saved === "original" ? "direct" : "encode";
    return <span className="block text-xs text-muted">
      {t("Saved quality · {quality}", { quality: qualityLabel(saved) })}
      {route && route !== preview && " · " + deliveryLabel(route)}
    </span>;
  }

  async function search() {
    setSearching(true);
    setError("");
    try {
      setDevices(await backend.castDevices());
    } catch (e) {
      setError((e as Error).message);
    } finally {
      setSearching(false);
    }
  }

  async function start(device: Device) {
    if (!s.location || connecting) return;
    if (pictureProblem) {
      setError(pictureProblem);
      return;
    }
    if (quality === "original" && needsAudioMix) {
      setError(t("Choose Automatic to keep your audio track and timing."));
      return;
    }
    const selectedQuality = remembered(device) ?? quality;
    if (previewError && selectedQuality === quality) return;
    const health = beginHealth("cast");
    const failed = trackAttempt();
    setPhase("connect");
    setConnecting(true);
    cancelled.current = false;
    setError("");
    try {
      timing.current = measureStartup("Chromecast");
      // A receiver-specific setting can need a different encoder than
      // the general preview. Never interrupt local playback to check it.
      if (selectedQuality !== quality || !preview) {
        preparing.current = true;
        await backend.castPreview(s.location, selectedQuality, destination);
        if (!preparing.current) { health?.cancel(); return; }
        preparing.current = false;
      }
      const target: Parameters<typeof backend.castStart>[0] = { name: device.name, address: device.address };
      if (server && streamKind) {
        const { id, url, username, createdAt } = server;
        target.streamServer = { id, url, username, createdAt, kind: streamKind };
        if (streamKind === "rd" && renew) target.streamServer.renew = true;
        if ((streamKind === "library" || rdEpisode) && autoNext) target.streamServer.autoNext = true;
      }
      const request = receiverOptions(s);
      preparing.current = !!request;
      const options = request ? await request : {};
      if (request && !preparing.current) { health?.cancel(); return; }
      preparing.current = false;
      selectReceiver(device);
      await backend.castStart({ ...target, ...options }, s.location, selectedQuality);
      // The global selector is a draft. Only confirmed playback is
      // remembered on this receiver, and never grants server access.
      try { localStorage.removeItem(preference); } catch { /* Optional. */ }
      // Delegated actions belong to this session only. A later handoff
      // starts with its own affirmative choice.
      if (target.streamServer) {
        const {id,url,username,createdAt,kind} = target.streamServer;
        rememberReceiver({ ...target, quality, streamServer: {id,url,username,createdAt,kind} });
      } else rememberReceiver({ ...target, quality: selectedQuality });
      castMilestone("accepted");
      timing.current();
      setOpen(false);
    } catch (e) {
      if (cancelled.current) { health?.cancel(); return; }
      const message = (e as Error).message;
      if (preparing.current) {
        preparing.current = false;
        health?.fail(e);
        failed("castStart");
        setError(message);
        return;
      }
      setOpen(false);
      health?.fail(message);
      if (message !== "Casting cancelled") {
        failed("castStart");
        usePlayer.setState({ castError: message.includes("Enable these RD+ permissions")
          ? t("Enable these RD+ permissions in the Kinora Server web app first.")
          : message.startsWith("No media request reached Kinora.")
          ? t("The TV could not reach Kinora. Allow local network access in your VPN and check Wi-Fi client isolation.")
          : message });
      }
    } finally {
      timing.current = null;
      setConnecting(false);
    }
  }

  function close() {
    cancelled.current = true;
    if (preparing.current) preparing.current = false;
    else if (connecting) void usePlayer.getState().send({ type: "stop" });
    setOpen(false);
  }

  return (
    <>
      <IconButton icon={Cast} label={t("Cast to Chromecast")} className="size-11 text-current" size={22} onClick={() => {
        setProfiles(castProfiles());
        setExplicit(false);
        setQuality(savedQuality());
        setOpen(true);
        if (!searching) void search();
      }} />
      <Dialog open={open} title={t("Cast to Chromecast")} onClose={close}>
        <p className="mb-3 text-sm text-muted">{server
          ? t("Once the TV starts, you can close Kinora. Open TV remote to reconnect.")
          : t("Keep Kinora open on the same Wi-Fi as your Chromecast.")}</p>
        {audio && <p className="mb-2 text-sm">{t("Audio on TV · {track}", { track: trackLabel(audio) })}
          {!!s.audioDelay && " · " + Math.round(s.audioDelay * 1000) + " ms"}</p>}
        <p className="mb-4 text-sm">{track ? t("Subtitles on TV · {track}", { track: trackLabel(track) })
          : t("No subtitles selected. Choose a track in the player before casting.")}</p>
        {s.secondarySubtitleTrack != null && <p className="mb-3 text-xs text-muted">
          {t("The TV shows the primary subtitle only. Both languages return on this device.")}
        </p>}
        {connecting ? (
          <div className="flex flex-wrap items-center justify-between gap-3">
            <p role="status" className="flex items-center gap-2">
              <LoaderCircle className="size-4 shrink-0 animate-spin text-accent" aria-hidden />
              {phase === "server" ? t("Starting adaptive video on your Kinora server…")
                : phase === "default-receiver" ? t("Switching to the standard Chromecast receiver…")
                : phase === "phone" ? t("Server playback unavailable. Trying this device…")
                : phase === "subtitles" ? t("Preparing subtitles…")
                : phase === "fallback" ? t("The TV rejected the format. Retrying at 720p…")
                : phase === "video" ? t("Preparing the first video segments…")
                : phase === "receiver" ? t("Opening the Chromecast receiver…")
                : phase === "load" ? t("Waiting for the TV to load the video…")
                : t("Connecting to Chromecast…")}
            </p>
            <PlaybackHealth /><Button onClick={close}>{t("Cancel")}</Button>
          </div>
        ) : (
          <>
            {error && <p role="alert" className="mb-3 text-sm text-danger">{error}</p>}
            <div className="pointer-events-auto mb-3 flex flex-wrap items-center justify-between gap-2">
              <span className="text-sm font-medium">{t("Cast quality")}</span>
              <Select<Quality | "saved"> label={t("Cast quality")} value={useSaved ? "saved" : quality} onChange={(value) => {
                setError("");
                setExplicit(value !== "saved");
                const next = value === "saved" ? "auto" : value;
                setQuality(next);
                try { localStorage.setItem(preference, next); } catch { /* Use for this session. */ }
              }} options={[
                ...(offerSaved ? [{ value: "saved" as const, label: t("Use saved TV choices") }] : []),
                { value: "auto", label: t("Automatic") },
                { value: "original", label: t("Original quality") },
                { value: "1080p", label: t("Convert to 1080p") },
                { value: "720p", label: t("Convert to 720p") },
              ]} />
            </div>
            <div className="mb-3 text-sm text-muted">
              {previewError ? <p className="text-danger">{previewError}</p> : preview
                ? <p>{t("Planned playback · {route}", { route: deliveryLabel(preview) })}</p>
                : <p>{t("Checking video, sound and subtitles…")}</p>}
              {profiles.length > 0 && <button type="button" className="mt-2 text-accent" onClick={() => {
                resetRoutes();
                setProfiles([]);
                setQuality("auto");
                setExplicit(false);
                try { localStorage.removeItem(preference); } catch { /* Optional. */ }
              }}>{t("Reset saved TV choices")}</button>}
            </div>
            {requiresPhone && streamKind && <p className="mb-3 text-sm text-muted">{t("The selected tracks or delay require this device.")}</p>}
            {streamKind === "rd" && !servers.length && (
              <p className="mb-3 text-sm text-muted">
                {t("For RD+, open Network → Kinora servers → Add server. Sign in with the HTTPS address of your server’s proxy. Both devices need the same public IP.")}
              </p>
            )}
            {canOffload && <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
              <span className="text-sm font-medium">{t("Play from")}</span>
              <Select<string> label={t("Play from")} value={selected} onChange={value => { setError(""); setSelected(value); }}
                options={[{ value: "", label: t("This device") },
                  ...servers.map(v => ({ value: String(v.id), label: v.name + " · " + v.username }))]} />
              {server && <p className="w-full break-words text-xs text-muted">{server.url}</p>}
            </div>}
            {server && streamKind === "rd" && <div className="mb-3 rounded-xl border border-line p-3">
              <p className="text-xs text-muted">{t("Optional. Enable RD+ permissions in the Kinora Server web app first. These choices apply to this Cast session only.")}</p>
              <Toggle label={t("Renew expired RD+ links")} checked={renew} onChange={setRenew} />
              {rdEpisode && <Toggle label={t("Play matching episodes from my RD+ cloud")} checked={autoNext} onChange={setAutoNext} />}
            </div>}
            {server && streamKind === "library" && <Toggle label={t("Play queued items on the server")} checked={autoNext} onChange={setAutoNext} />}
            {server && track?.external && <p className="mb-3 text-sm text-muted">{t("The selected subtitle text will be sent to this server.")}</p>}
            {picture && pictureProblem !== error && <p className="mb-3 text-sm text-muted">
              {pictureProblem ?? t("The server will burn this subtitle into the picture. Change it in TV remote on server 3.6 or later.")}
            </p>}
            <p className="mb-3 text-xs text-muted">{server
              ? streamKind === "library"
                ? autoNext ? t("The server plays this file and the next items from its library.") : t("The server plays this file only.")
                : streamKind === "torrent"
                ? t("This server joins the public torrent. Peers can see its IP address. Start the server with --allow-torrent-cast.")
                : t("The server receives a temporary RD+ video link. Use a trusted network and the same public IP for both devices.")
              : quality === "original"
              ? t("Your Chromecast must support the original file.")
              : libraryRelay && preview === "server"
                ? t("Kinora will try adaptive video from your home server first. Keep this device connected for playback controls and fallback.")
                : t("Converting video uses more battery. Try 720p if playback stutters.")}</p>
            <div className="flex items-center justify-between gap-2">
              <p role="status" className="text-sm text-muted">
                {searching ? t("Looking for devices…") : devices.length ? t("Choose a device") : t("No Chromecast found. Try its IP address.")}
              </p>
              <IconButton icon={RefreshCw} label={t("Search again")} disabled={searching} onClick={() => void search()} />
            </div>
            {devices.map((device) => (
              <button type="button" className="mt-2 flex w-full items-center gap-3 rounded-xl bg-surface-2 p-3 text-left hover:bg-surface-3"
                key={device.address} onClick={() => void start(device)}>
                <Tv size={20} className="text-accent" />
                <span className="min-w-0 flex-1 truncate">{device.name}
                  {savedLabel(device)}
                </span>
                <span className="text-xs text-muted">{device.address}</span>
              </button>
            ))}
            {savedLabel({ address: address.trim() })}
            <form className="mt-5 flex gap-2 border-t border-line pt-4" onSubmit={(event) => {
              event.preventDefault();
              void start({ name: address.trim(), address: address.trim() });
            }}>
              <TextInput className="pointer-events-auto min-w-0 flex-1" aria-label={t("Chromecast IP address")} placeholder="192.168.1.25"
                value={address} onChange={(e) => setAddress(e.target.value)} />
              <Button type="submit" variant="primary" icon={Cast} disabled={!address.trim()}>{t("Start casting")}</Button>
            </form>
          </>
        )}
      </Dialog>
    </>
  );
}
