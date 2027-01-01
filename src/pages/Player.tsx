import { useEffect, useState, type ReactNode } from "react";
import { useNavigate } from "react-router";
import {
  Camera,
  Cast,
  ChevronLeft,
  ChevronRight,
  Film,
  FolderOpen,
  ListVideo,
  Music2,
  PictureInPicture2,
  Repeat,
  StepBack,
  StepForward,
  SlidersHorizontal,
} from "lucide-react";
import clsx from "clsx";
import { Button, Card, EmptyState, ErrorState, IconButton } from "@/components/ui";
import { cloudFile } from "@/services/debrid";
import { useBack } from "@/lib/back";
import { SeekBar } from "@/components/SeekBar";
import { SkipSegment } from "@/components/SkipSegment";
import { VideoArea, useVideoAreaAvailable } from "@/components/VideoArea";
import { TrackScope } from "@/components/TrackOptions";
import { AudioMenu, FullscreenButton, QueueMenu, SpeedMenu, SubtitleMenu, TransportButtons, VolumeControl } from "@/components/PlayerControls";
import { displayName, formatTime, trackLabel } from "@/lib/format";
import { TorrentWait } from "@/components/TorrentWait";
import { PlaybackHealth } from "@/components/PlaybackHealth";
import { ScreenHandoff } from "@/components/ScreenHandoff";
import { CastButton, CastQualityControl } from "@/components/CastButton";
import { WatchScreen } from "@/components/WatchScreen";
import { parseStreamLocation, streamResume } from "@/services/streamResume";
import { deliveryLabel } from "@/services/castDelivery";
import { backend } from "@/services/backend";
import { isAndroid } from "@/lib/device";
import { cancelAutoplay, isActive, usePlayer } from "@/stores/player";
import { useSettings } from "@/stores/settings";
import { openFileDialog, takeScreenshot } from "@/hooks/usePlayerShortcuts";
import type { PlaybackSnapshot, TrackKind, VideoAdjustments } from "@/types/api";
import { msg, t } from "@/i18n";

const ASPECTS = [
  { value: "no", label: msg("Original") },
  { value: "16:9", label: "16:9" },
  { value: "4:3", label: "4:3" },
  { value: "21:9", label: "21:9" },
  { value: "2.35:1", label: "2.35:1" },
  { value: "1.85:1", label: "1.85:1" },
  { value: "1:1", label: "1:1" },
];

function ChangeStreamSource({ location, title }: { location: string; title: string }) {
  const navigate = useNavigate();
  if (cloudFile(location)) {
    return <Button onClick={() => navigate("/settings/streams", { state: { debrid: true } })}>Real-Debrid</Button>;
  }
  const choose = async () => {
    const { snapshot, send, cloudFailure } = usePlayer.getState();
    const active = isActive(snapshot) && snapshot.location === location;
    if (active && !snapshot.paused) await send({ type: "pause" });
    const positionMs = active && !snapshot.checkingResume && snapshot.position > 0
      ? Math.round(snapshot.position * 1000)
      : (await backend.playbackPosition(location).catch(() => null))?.positionMs ?? 0;
    const resume = await streamResume(location, positionMs, title);
    if (resume && cloudFailure?.location === location) resume.cloudFailure = cloudFailure;
    navigate("/streams", { state: { resume }, replace: !active });
  };
  return <Button variant="primary" onClick={() => void choose()}>{t("Choose another source")}</Button>;
}

export function PlayerPage() {
  const s = usePlayer((p) => p.snapshot);
  const error = usePlayer((p) => p.error);
  const upcoming = usePlayer((p) => p.upcoming);
  useBack(!!upcoming, cancelAutoplay);
  useEffect(() => () => cancelAutoplay(), []);
  const navigate = useNavigate();
  const current = usePlayer((p) => p.queue?.current != null ? p.queue.entries[p.queue.current] : undefined);
  if (error && !isActive(s)) return <ErrorState page error={error} onRetry={() => usePlayer.getState().refresh()} />;
  if (!isActive(s)) {
    if (upcoming) {
      return (
        <EmptyState page icon={Film} title={upcoming.title ?? t("Next episode")}
          action={upcoming.failed && upcoming.location
            ? <ChangeStreamSource location={upcoming.location} title={upcoming.title ?? ""} />
            : <Button autoFocus onClick={cancelAutoplay}>{t("Cancel")}</Button>}>
          {upcoming.failed ? t("Could not start the next episode.") : t("Loading the next episode…")}
        </EmptyState>
      );
    }
    if (current && parseStreamLocation(current.location)) {
      return (
        <EmptyState page icon={Film} title={current.title}
          action={<><TorrentWait key={current.location} location={current.location} />
            <ChangeStreamSource location={current.location} title={current.title} /><PlaybackHealth /></>}>
          {t("Your saved position follows you when you change sources.")}
        </EmptyState>
      );
    }
    return (
      <EmptyState
        page
        icon={Film}
        title={t("Nothing is playing")}
        action={<Button icon={FolderOpen} variant="primary" onClick={() => void openFileDialog()}>{t("Open file")}</Button>}
      >
        {t("Open a file or a stream URL. Kinora plays anything mpv and FFmpeg understand.")}
        <div className="mt-3">
          <button type="button" className="text-accent hover:underline" onClick={() => navigate("/network")}>{t("Open a URL instead")}</button>
        </div>
      </EmptyState>
    );
  }
  return <NowPlaying s={s} />;
}

function NowPlaying({ s }: { s: PlaybackSnapshot }) {
  const route = usePlayer(p => p.castRoute);
  const send = usePlayer((p) => p.send);
  const surface = useSettings((x) => x.settings?.playback.video_surface ?? "window");
  const embeddable = useVideoAreaAvailable();
  // Linux reports whether the current display supports the native video area.
  const embedded = surface === "embedded" && embeddable;
  const ownWindow = surface === "window" || (surface === "embedded" && !embeddable && !isWindows());
  const entry = usePlayer((p) => (p.queue?.current != null ? p.queue.entries[p.queue.current] : undefined));
  const fromQueue = entry?.location === s.location ? entry : undefined;
  const title = fromQueue?.title || s.mediaTitle || displayName(s.location!);
  const video = s.tracks.find((track) => track.kind === "video" && track.id === s.videoTrack);
  const audio = s.tracks.find((track) => track.kind === "audio" && track.id === s.audioTrack);

  const panels = (
    <>
      {s.location && parseStreamLocation(s.location) && <ChangeStreamSource location={s.location} title={title} />}
      {s.chapters.length > 0 && <Chapters s={s} />}
      {s.hasVideo && <SyncPanel s={s} />}
      {s.hasVideo && <PicturePanel s={s} />}
      <TrackList s={s} />
    </>
  );
  if (s.castDevice) {
    const sub = s.tracks.find((track) => track.kind === "subtitle" && track.id === s.subtitleTrack);
    return (
      <Card>
        <div className="mx-auto flex max-w-2xl flex-col items-center gap-5 py-6">
          <Cast size={44} className="text-accent" />
          <p className="max-w-full break-words text-center text-accent">{t("Casting to {device}", { device: s.castDevice })}
            {s.castServer && <span className="block text-sm text-muted">{t("Video from {server}", { server: s.castServer })}</span>}
          </p>
          {route && <p className="text-sm text-muted">{deliveryLabel(route)}</p>}
          <h1 className="max-w-full truncate text-2xl font-semibold">{title}</h1>
          {sub && <p className="text-sm text-muted">{t("Subtitles on TV · {track}", { track: trackLabel(sub) })}</p>}
          {s.buffering && (
            <div role="status" className="text-center">
              <p>{s.cacheSeconds == null
                ? t("Buffering")
                : s.cacheSeconds < 1
                  ? t("Preparing more video…")
                  : t("Waiting for the TV · {n} s ready", { n: Math.floor(s.cacheSeconds) })}</p>
              <p className="mt-1 text-sm text-muted">{s.castServer
                ? t("Check the server connection or try casting from this device.")
                : (s.cacheSeconds ?? 0) >= 4 ? t("Video is ready. Check the TV’s Wi-Fi connection.")
                : t("If buffering continues, try 720p or another source.")}</p>
            </div>
          )}
          <div className="w-full">
            <SeekBar position={s.position} duration={s.duration} chapters={s.chapters} onSeek={(seconds) => send({ type: "seek_to", seconds })} />
          </div>
          <SkipSegment s={s} />
          <TransportButtons s={s} size="lg" />
          <div className="flex items-center gap-3">
            <VolumeControl s={s} />
            {s.tracks.filter(track => track.kind === "audio" && !track.external).length > 1 && <AudioMenu s={s} />}
            <SubtitleMenu s={s} />
          </div>
          {s.location && parseStreamLocation(s.location) && <ChangeStreamSource location={s.location} title={title} />}
          <CastQualityControl s={s} />
          <PlaybackHealth s={s} compact={false} />
          <ScreenHandoff s={s} /><Button icon={Cast} onClick={() => void send({ type: "stop" })}>{t("Stop casting")}</Button>
        </div>
      </Card>
    );
  }
  if (isAndroid() && s.hasVideo) {
    return <WatchScreen s={s} title={title} subtitle={fromQueue?.subtitle}
      stallAction={s.location && parseStreamLocation(s.location) ? <>
        <TorrentWait key={s.location} location={s.location} />
        <ChangeStreamSource location={s.location} title={title} />
      </> : null}
    >{panels}</WatchScreen>;
  }

  return (
    <div className="flex flex-col gap-6">
      {embedded && s.hasVideo && <VideoArea aspect={s.width && s.height ? s.width / s.height : 16 / 9} />}
      <div className="relative overflow-hidden rounded-3xl border border-line bg-surface">
        <div className="pointer-events-none absolute -top-40 -right-32 size-[520px] rounded-full accent-gradient opacity-[0.12] blur-3xl" />
        <div className="relative flex items-center gap-8 p-8 phone:flex-col phone:items-stretch phone:gap-5 phone:p-5">
          <div className="accent-gradient flex size-36 shrink-0 items-center phone:mx-auto phone:size-48 justify-center rounded-2xl text-white shadow-card">
            {s.hasVideo ? <Film size={56} strokeWidth={1.5} /> : <Music2 size={56} strokeWidth={1.5} />}
          </div>
          <div className="min-w-0 flex-1">
            <div className="float-right">
              <PlaybackHealth s={s} />
              {s.hasVideo && <><ScreenHandoff s={s} /><CastButton key={s.location} s={s} /></>}
            </div>
            <div className="mb-1 text-xs font-semibold tracking-[0.1em] text-accent uppercase">
              {s.buffering ? t("Buffering") : s.paused ? t("Paused") : t("Now playing")}
            </div>
            {s.location && parseStreamLocation(s.location) && (s.buffering || s.checkingResume) &&
              <TorrentWait key={s.location} location={s.location} />}
            <h1 className="truncate font-display text-3xl font-semibold tracking-tight phone:text-xl" title={title}>{title}</h1>
            {fromQueue?.subtitle && <p className="mt-1 truncate text-base text-muted">{fromQueue.subtitle}</p>}
            {!parseStreamLocation(s.location!) && <p className="mt-1 truncate text-sm text-faint" title={s.location!}>{s.location}</p>}
            <div className="mt-4 flex flex-wrap gap-2 text-xs">
              {s.width && s.height && <Badge>{s.width}×{s.height}</Badge>}
              {video?.codec && <Badge>{video.codec.toUpperCase()}</Badge>}
              {audio && <Badge>{trackLabel({ ...audio, title: null, language: null })}</Badge>}
              <Badge tone={s.hwdec ? "accent" : undefined}>{s.hwdec ? t("Hardware · {decoder}", { decoder: s.hwdec }) : s.hasVideo ? t("Software decoding") : t("Audio")}</Badge>
              {s.cacheSeconds != null && s.cacheSeconds > 0 && <Badge>{t("Buffered {n} s", { n: Math.round(s.cacheSeconds) })}</Badge>}
            </div>
            {s.hasVideo && ownWindow && (
              <p className="mt-4 text-xs text-muted">{t("Video is shown in the player window. These controls and the keyboard shortcuts work in both windows.")}</p>
            )}
          </div>
        </div>
        <div className="relative border-t border-line px-8 py-5 phone:px-3">
          <SeekBar
            position={s.position}
            duration={s.duration}
            chapters={s.chapters}
            loopA={s.abLoopA}
            loopB={s.abLoopB}
            onSeek={(seconds) => send({ type: "seek_to", seconds })}
          />
          {s.hasVideo && <SkipSegment s={s} className="mt-3" />}
          <div className="mt-3 grid grid-cols-[1fr_auto_1fr] items-center phone:flex phone:flex-col phone:gap-3">
            <div className="flex items-center gap-1 phone:order-3">
              <IconButton icon={StepBack} label={t("Previous frame (,)")} onClick={() => send({ type: "frame_back_step" })} disabled={!s.hasVideo} />
              <IconButton icon={StepForward} label={t("Next frame (.)")} onClick={() => send({ type: "frame_step" })} disabled={!s.hasVideo} />
              <IconButton
                icon={Repeat}
                label={s.abLoopA == null ? t("Set loop start (B)") : s.abLoopB == null ? t("Set loop end (B)") : t("Clear A-B loop (B)")}
                active={s.abLoopA != null}
                onClick={() => send({ type: "cycle_ab_loop" })}
              />
              {s.abLoopA != null && (
                <span className="text-xs tabular-nums text-accent">
                  A {formatTime(s.abLoopA)}{s.abLoopB != null && ` – B ${formatTime(s.abLoopB)}`}
                </span>
              )}
            </div>
            <TransportButtons s={s} size="lg" />
            <div className="flex items-center justify-end gap-1 phone:order-2 phone:flex-wrap phone:justify-center">
              <QueueMenu />
              <SpeedMenu s={s} />
              <AudioMenu s={s} />
              <SubtitleMenu s={s} />
              <IconButton icon={Camera} label={t("Screenshot (S)")} onClick={() => void takeScreenshot()} disabled={!s.hasVideo} />
              {!isAndroid() && <IconButton
                icon={PictureInPicture2}
                label={t("Keep player window on top")}
                active={s.onTop}
                onClick={() => send({ type: "set_on_top", onTop: !s.onTop })}
                disabled={!s.hasVideo || !ownWindow}
              />}
              {!isAndroid() && <FullscreenButton />}
              {/* A phone has buttons for it. */}
              {!isAndroid() && <VolumeControl s={s} />}
            </div>
          </div>
        </div>
      </div>

      <div className="grid gap-6 lg:grid-cols-2">
        {panels}
      </div>
    </div>
  );
}

function Badge({ children, tone }: { children: ReactNode; tone?: "accent" }) {
  return (
    <span className={clsx("rounded-md px-2 py-1 font-medium", tone === "accent" ? "bg-accent-soft text-accent" : "bg-surface-2 text-muted")}>
      {children}
    </span>
  );
}

function PanelTitle({ icon: Icon, children, action }: { icon: typeof Film; children: ReactNode; action?: ReactNode }) {
  return (
    <div className="mb-3 flex items-center gap-2 text-sm font-semibold">
      <Icon size={16} className="text-accent" /> <span className="flex-1">{children}</span> {action}
    </div>
  );
}

function Chapters({ s }: { s: PlaybackSnapshot }) {
  const send = usePlayer((p) => p.send);
  return (
    <Card>
      <PanelTitle
        icon={ListVideo}
        action={
          <div className="flex">
            <IconButton icon={ChevronLeft} label={t("Previous chapter")} onClick={() => send({ type: "step_chapter", delta: -1 })} />
            <IconButton icon={ChevronRight} label={t("Next chapter")} onClick={() => send({ type: "step_chapter", delta: 1 })} />
          </div>
        }
      >
        {t("Chapters")}
      </PanelTitle>
      <ol className="flex max-h-64 flex-col gap-0.5 overflow-y-auto">
        {s.chapters.map((c, i) => (
          <li key={`${c.time}-${i}`}>
            <button
              type="button"
              onClick={() => send({ type: "set_chapter", index: i })}
              className={clsx(
                "flex w-full items-center gap-3 rounded-lg px-3 py-2 text-left text-sm transition-colors",
                s.chapter === i ? "bg-accent-soft text-fg" : "text-muted hover:bg-surface-2 hover:text-fg",
              )}
            >
              <span className="w-6 text-xs tabular-nums text-faint">{i + 1}</span>
              <span className="flex-1 truncate">{c.title || t("Chapter {n}", { n: i + 1 })}</span>
              <span className="text-xs tabular-nums text-faint">{formatTime(c.time)}</span>
            </button>
          </li>
        ))}
      </ol>
    </Card>
  );
}

function DelayControl({ label, value, onChange }: { label: string; value: number; onChange: (v: number) => void }) {
  const step = (d: number) => onChange(Math.round((value + d) * 1000) / 1000);
  return (
    <div className="flex items-center justify-between py-2 phone:flex-wrap">
      <span className="text-sm">{label}</span>
      <div className="flex items-center gap-1">
        <Button variant="ghost" className="h-8 px-2.5" onClick={() => step(-0.1)} aria-label={`${label} −100 ms`}>{t("−0.1s")}</Button>
        <span className={clsx("w-20 text-center text-sm tabular-nums", value !== 0 && "text-accent")}>
          {value > 0 ? "+" : ""}{(value * 1000).toFixed(0)} ms
        </span>
        <Button variant="ghost" className="h-8 px-2.5" onClick={() => step(0.1)} aria-label={`${label} +100 ms`}>{t("+0.1s")}</Button>
        <Button variant="ghost" className="h-8 px-2.5" onClick={() => onChange(0)} disabled={value === 0}>{t("Reset")}</Button>
      </div>
    </div>
  );
}

function SyncPanel({ s }: { s: PlaybackSnapshot }) {
  const send = usePlayer((p) => p.send);
  return (
    <Card>
      <PanelTitle icon={SlidersHorizontal}>{t("Synchronisation and aspect")}</PanelTitle>
      <TrackScope s={s} />
      <DelayControl label={t("Subtitle delay")} value={s.subtitleDelay} onChange={(v) => send({ type: "set_subtitle_delay", seconds: v })} />
      <DelayControl label={t("Audio delay")} value={s.audioDelay} onChange={(v) => send({ type: "set_audio_delay", seconds: v })} />
      <div className="flex items-center justify-between py-2 phone:flex-wrap phone:gap-2">
        <span className="text-sm">{t("Aspect ratio")}</span>
        <div className="flex flex-wrap justify-end gap-1">
          {ASPECTS.map((a) => (
            <button
              key={a.value}
              type="button"
              onClick={() => send({ type: "set_aspect", aspect: a.value })}
              className={clsx(
                "rounded-md px-2 py-1 text-xs font-medium transition-colors touch:h-9 touch:px-3",
                s.aspectOverride === a.value ? "bg-accent-soft text-accent" : "text-muted hover:bg-surface-2",
              )}
            >
              {t(a.label)}
            </button>
          ))}
        </div>
      </div>
    </Card>
  );
}

const SLIDER_LABELS: Record<"brightness" | "contrast" | "saturation" | "gamma" | "hue", string> = {
  brightness: msg("Brightness"),
  contrast: msg("Contrast"),
  saturation: msg("Saturation"),
  gamma: msg("Gamma"),
  hue: msg("Hue"),
};

const TRACK_KINDS: Record<TrackKind, string> = { video: msg("Video"), audio: msg("Audio"), subtitle: msg("Subtitle") };

const NEUTRAL: VideoAdjustments = { brightness: 0, contrast: 0, saturation: 0, gamma: 0, hue: 0, deinterlace: false, rotate: 0, flipHorizontal: false };

function PicturePanel({ s: _s }: { s: PlaybackSnapshot }) {
  const send = usePlayer((p) => p.send);
  const [adj, setAdj] = useState<VideoAdjustments>(NEUTRAL);
  const apply = (next: VideoAdjustments) => {
    setAdj(next);
    void send({ type: "set_video_adjustments", adjustments: next });
  };
  const sliders: (keyof Pick<VideoAdjustments, "brightness" | "contrast" | "saturation" | "gamma" | "hue">)[] = [
    "brightness", "contrast", "saturation", "gamma", "hue",
  ];
  return (
    <Card>
      <PanelTitle icon={SlidersHorizontal} action={<Button variant="ghost" className="h-8" onClick={() => apply(NEUTRAL)}>{t("Reset")}</Button>}>
        {t("Picture")}
      </PanelTitle>
      {sliders.map((k) => (
        <label key={k} className="flex items-center gap-3 py-1.5 text-sm">
          <span className="w-24">{t(SLIDER_LABELS[k])}</span>
          <input
            type="range"
            min={-100}
            max={100}
            value={adj[k]}
            aria-label={t(SLIDER_LABELS[k])}
            onChange={(e) => apply({ ...adj, [k]: Number(e.target.value) })}
            className="flex-1 accent-[var(--k-accent)]"
          />
          <span className="w-10 text-right text-xs tabular-nums text-muted">{adj[k]}</span>
        </label>
      ))}
      <div className="mt-2 flex flex-wrap gap-2">
        <Button variant={adj.deinterlace ? "primary" : "secondary"} className="h-8" onClick={() => apply({ ...adj, deinterlace: !adj.deinterlace })}>
          {t("Deinterlace")}
        </Button>
        <Button variant={adj.flipHorizontal ? "primary" : "secondary"} className="h-8" onClick={() => apply({ ...adj, flipHorizontal: !adj.flipHorizontal })}>
          {t("Mirror")}
        </Button>
        <Button className="h-8" onClick={() => apply({ ...adj, rotate: (adj.rotate + 90) % 360 })}>{t("Rotate {degrees}°", { degrees: adj.rotate })}</Button>
      </div>
    </Card>
  );
}

function TrackList({ s }: { s: PlaybackSnapshot }) {
  return (
    <Card>
      <PanelTitle icon={Film}>{t("Streams")}</PanelTitle>
      <table className="w-full text-sm">
        <tbody>
          {s.tracks.map((track) => {
            const selected =
              (track.kind === "video" && track.id === s.videoTrack) ||
              (track.kind === "audio" && track.id === s.audioTrack) ||
              (track.kind === "subtitle" && track.id === s.subtitleTrack);
            return (
              <tr key={`${track.kind}-${track.id}`} className="border-b border-line last:border-0">
                <td className="w-24 py-2 text-xs font-semibold tracking-wide text-faint uppercase">{TRACK_KINDS[track.kind] ? t(TRACK_KINDS[track.kind]) : track.kind}</td>
                <td className="py-2">{track.kind === "video" ? [track.codec?.toUpperCase(), track.width && `${track.width}×${track.height}`].filter(Boolean).join(" · ") : trackLabel(track)}</td>
                <td className="py-2 text-right text-xs text-accent">{selected ? t("Active") : ""}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </Card>
  );
}

function isWindows(): boolean {
  return navigator.userAgent.includes("Windows");
}
