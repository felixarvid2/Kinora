import { useNavigate } from "react-router";
import { useEffect, useState } from "react";
import { Cast, Pause, Play, Volume2, VolumeX } from "lucide-react";
import { deliveryLabel } from "@/services/castDelivery";
import { backend, on } from "@/services/backend";
import { formatTime } from "@/lib/format";
import { languageName } from "@/lib/languages";
import { useOpenHistory } from "@/hooks/useOpenHistory";
import { t } from "@/i18n";
import { toast } from "@/stores/toasts";
import type { RemoteServer, TvSession } from "@/types/api";
import { endHealth, observeHealth, serverAttempt } from "@/services/playbackHealth";
import { FailureAdvice, PlaybackHealth } from "./PlaybackHealth";
import { Dialog } from "./Dialog";
import { Button, IconButton, Select, Toggle } from "./ui";

function sameLogin(a: RemoteServer, b: RemoteServer) {
  return a.id === b.id && a.username === b.username && a.url === b.url && a.createdAt === b.createdAt;
}

type Remote = { server: RemoteServer; session: TvSession };
type Action = Parameters<typeof backend.tvControl>[2];

function remoteState(s: TvSession) {
  return { castDevice: "server", paused: s.paused, buffering: s.buffering, cacheSeconds: null, encoder: s.encoder };
}

export function ServerRemote() {
  const [sessions, setSessions] = useState<Remote[]>([]);
  const [open, setOpen] = useState<string>();
  const [refresh, setRefresh] = useState(0);
  const [follow, setFollow] = useState<{ server: number; session: string }>();
  const [handoff, setHandoff] = useState<{ session: string; server: number; active: () => boolean }>();
  const navigate = useNavigate();
  const [checked, setChecked] = useState(false);
  const [resuming, setResuming] = useState(false);
  useEffect(() => setChecked(false), [open]);
  const choose = useOpenHistory({ chooseSource: true });

  useEffect(() => {
    const off = on<[number, string]>("cast-remote", ([server, session]) => {
      setFollow({ server, session });
      setHandoff({ server, session, active: serverAttempt() });
      setRefresh(n => n + 1);
    });
    const resume = () => { if (!document.hidden) setRefresh(n => n + 1); };
    window.addEventListener("focus", resume);
    document.addEventListener("visibilitychange", resume);
    return () => {
      void off.then(dispose => dispose());
      window.removeEventListener("focus", resume);
      document.removeEventListener("visibilitychange", resume);
    };
  }, []);

  useEffect(() => {
    let removed = false;
    let timer: ReturnType<typeof setTimeout>;
    const pending = new Map<number, RemoteServer>();
    const poll = async () => {
      if (!document.hidden) {
        const servers = await backend.remoteServers().catch(() => []);
        if (removed) return;
        // An offline server must not delay the controls of a reachable one.
        const currentLogin = (server: RemoteServer) => servers.some(s => sameLogin(s, server));
        setSessions(previous => previous.filter(entry => currentLogin(entry.server)));
        for (const [id, server] of pending) {
          if (!currentLogin(server)) pending.delete(id);
        }
        // Poll each login independently. Skip blocked requests, and ignore
        // their replies after a sign-out or a different login with the same id.
        servers.forEach(async server => {
          if (pending.has(server.id)) return;
          pending.set(server.id, server);
          const list = await backend.tvSessions(server.id).catch(() => []);
          if (removed || pending.get(server.id) !== server) return;
          pending.delete(server.id);
          if (!Array.isArray(list)) return;
          const current = list.filter(s => !["stopped", "finished"].includes(s.phase));
          setSessions(previous => [...previous.filter(s => s.server.id !== server.id),
            ...current.map(session => ({ server, session }))]);
          if (server.id === follow?.server) {
            const target = current.find(s => s.id === follow.session);
            if (target) setOpen(target.id);
            setFollow(undefined);
          }
        });
      }
      if (!removed) timer = setTimeout(poll, open || follow !== undefined ? 1000 : 15000);
    };
    void poll();
    return () => { removed = true; clearTimeout(timer); };
  }, [open, refresh, follow]);

  useEffect(() => {
    if (!handoff?.active()) return;
    const remote = sessions.find(v => v.server.id === handoff.server && v.session.id === handoff.session)?.session;
    if (remote?.phase === "playing") {
      observeHealth({ ...remoteState(remote), position: remote.positionMs / 1000, idle: false });
    } else if (remote?.phase === "failed" || remote?.phase === "needs_phone") {
      endHealth(remote.reconnecting ? "receiverLost" : remote.encoder?.busy ? "encoderBusy" : remote.encoder?.failed ? "conversionFailed"
        : remote.phase === "needs_phone" ? "sourceUnavailable" : "failed");
    }
  }, [handoff, sessions]);

  const selected = sessions.find(v => v.session.id === open);
  const s = selected?.session;
  useEffect(() => {
    if (open && !selected) setOpen(undefined);
  }, [open, selected]);
  const resumeLibrary = async () => {
    if (!selected || !s || s.item == null || !checked || resuming || s.phase !== "failed") return;
    setResuming(true);
    try {
      // The server saves the last confirmed picture before publishing failure.
      await backend.playRemote(selected.server.id, [s.item], 0, [s.title]);
      setOpen(undefined);
      navigate("/player");
    } catch (e) { toast.error((e as Error).message); }
    finally { setResuming(false); }
  };
  const control = async (command: Action) => {
    if (!selected) return;
    try {
      await backend.tvControl(selected.server.id, selected.session.id, command);
      if (command.action === "stop") setOpen(undefined);
      setRefresh(n => n + 1);
    } catch (e) { toast.error((e as Error).message); }
  };
  if (!sessions.length) return null;
  return <>
    <div className="flex shrink-0 gap-3 overflow-x-auto border-t border-line bg-surface px-4 py-2">
      {sessions.map(({session}) => <button key={session.id} onClick={() => setOpen(session.id)}
        className="flex min-w-0 items-center gap-2 text-sm hover:text-accent">
        <Cast size={18} className="shrink-0 text-accent" />
        <span className="shrink-0 font-semibold">{t("TV remote")}</span>
        <span className="truncate">{session.title}</span>
        <span className="text-muted">{formatTime(session.positionMs / 1000)}</span>
      </button>)}
    </div>
    {selected && s && <Dialog open title={t("TV remote")} onClose={() => setOpen(undefined)}>
      <div className="space-y-4">
        <div>
          <p className="break-words font-semibold">{s.title}</p>
          <p className="text-sm text-muted">{selected.server.name} · {s.receiver}</p>
          {s.remaining > 0 && <p className="text-sm text-muted">{t("Queued on server · {count}", { count: s.remaining })}</p>}
        </div>
        {s.phase === "starting" ? <p>{t("Starting adaptive video on your Kinora server…")}</p>
          : s.phase === "playing" ? <>
            <div className="flex items-center gap-2 text-sm tabular-nums">
              {formatTime(s.positionMs / 1000)}
              <RemoteSlider label={t("Seek")} max={s.durationMs} value={s.positionMs}
                send={positionMs => void control({action: "seek", positionMs})} />
              {formatTime(s.durationMs / 1000)}
            </div>
            {s.delivery && <p className="text-sm text-muted">{deliveryLabel(s.delivery, true)}</p>}
            <PlaybackHealth s={remoteState(s)} compact={false}
              showTimeline={handoff?.session === s.id && handoff.server === selected.server.id && handoff.active()} />
            {s.reconnecting ? <p role="status">{t("Reconnecting the remote. Video may still be playing on TV.")}</p>
              : s.buffering && <p role="status">{t("Buffering")}</p>}
            {s.jumps?.filter(j => s.positionMs >= j.start * 1000 && s.positionMs < j.end * 1000).map(j =>
              <Button key={j.kind} onClick={() => void control({action: "seek", positionMs: Math.round(j.end * 1000)})}>
                {j.kind === "intro" ? t("Skip intro") : t("Skip credits")}
              </Button>)}
            {s.revision !== undefined && [true, false].map(audio => {
              const choices = s.tracks?.filter(track => track.audio === audio);
              if (!choices?.length || (audio && choices.length === 1)) return null;
              const active = choices.find(track => track.selected);
              const label = audio ? t("Audio track") : t("Subtitles");
              const options = choices.map((track, i) => ({
                value: String(track.id),
                label: [languageName(track.language), "#" + (i + 1), track.hearingImpaired && "SDH", track.forced && t("Forced")].filter(Boolean).join(" · "),
              }));
              if (!audio) options.unshift({ value: "", label: t("Off") });
              return <div key={label} className="flex flex-wrap items-center justify-between gap-2 text-sm">
                <span>{label}</span>
                <Select label={label} value={String(active?.id ?? "")} options={options}
                  onChange={value => void control({action: "track", audio, id: value ? Number(value) : null, revision: s.revision!})} />
              </div>;
            })}
            <div className="flex items-center gap-3">
              <Button variant="primary" icon={s.paused ? Play : Pause}
                onClick={() => void control({action: s.paused ? "play" : "pause"})}>{s.paused ? t("Play") : t("Pause")}</Button>
              <IconButton icon={s.muted ? VolumeX : Volume2} label={s.muted ? t("Unmute") : t("Mute")}
                onClick={() => void control({action: "mute", muted: !s.muted})} />
              <RemoteSlider label={t("Volume")} max={100} value={Math.round(s.volume)}
                send={volume => void control({action: "volume", volume})} />
            </div>
          </> : <>
            {s.reconnecting ? <FailureAdvice error="Chromecast stopped responding" />
              : s.encoder?.busy || s.encoder?.failed
              ? <FailureAdvice error={s.encoder.busy ? "Encoder busy" : "Video conversion failed"} />
              : <p role="alert">{s.phase === "needs_phone"
              ? t("Select a fresh RD+ source on this device to continue at {time}.", {time: formatTime(s.positionMs / 1000)})
              : t("Server playback stopped at {time}. Check the server and the TV connection.", {time: formatTime(s.positionMs / 1000)})}</p>}
            {s.item != null && s.phase === "failed" && <>
              <Toggle label={t("I’ve checked that the TV has stopped")} checked={checked} onChange={setChecked} />
              <Button disabled={!checked || resuming} onClick={() => void resumeLibrary()}>{t("Continue on this device")}</Button>
            </>}
            {s.location && <Button onClick={() => { setOpen(undefined); void choose(s.location!, s.title, s.positionMs); }}>
              {t("Choose another source")}</Button>}
          </>}
        {s.phase === "playing" && (s.autoNext || (s.remaining > 0 && s.canStopAfter)) &&
          <Button onClick={() => void control({action: "stopAfterCurrent"})}>{t("Stop after this video")}</Button>}
        {(s.renew || s.autoNext) && <Button onClick={() => void control({action: "revokeDebrid"})}>
          {t("Revoke RD+ permissions for this account")}</Button>}
        <Button onClick={() => void control({action: "stop"})}>
          {s.phase === "playing" || s.phase === "starting" ? t("Stop casting") : t("Dismiss")}</Button>
      </div>
    </Dialog>}
  </>;
}

// Keep scrubbing local while status polls keep updating the remote clock.
function RemoteSlider({label, max, value, send}: {label: string; max: number; value: number; send: (n: number) => void}) {
  const [drag, setDrag] = useState<number>();
  const commit = () => {
    if (drag !== undefined) send(drag);
    setDrag(undefined);
  };
  return <input type="range" min={0} max={max} value={drag ?? value} aria-label={label}
    className="min-w-0 flex-1 accent-accent" onChange={e => setDrag(e.currentTarget.valueAsNumber)}
    onPointerUp={commit} onPointerCancel={() => setDrag(undefined)} onKeyUp={commit} onBlur={commit} />;
}
