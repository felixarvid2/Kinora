import { useState, useSyncExternalStore } from "react";
import { Activity } from "lucide-react";
import { msg, t } from "@/i18n";
import {
  classifyFailure, healthRevision, subscribeHealth, timeline, waitingReason,
  type Milestone, type Point, type Problem,
} from "@/services/playbackHealth";
import { setMeasuring, startupTimes } from "@/services/startupTimes";
import { Dialog } from "./Dialog";
import { Button, IconButton, Toggle } from "./ui";

const problems: Record<Problem, string> = {
  networkError: msg("Could not reach the provider"),
  sourceSlow: msg("The source took too long to respond"),
  sourceUnavailable: msg("The source is no longer available"),
  bufferEmpty: msg("Less than a second of video is buffered"),
  buffering: msg("Waiting for more video"),
  waitingForTv: msg("Video is buffered but the TV is waiting"),
  encoderBusy: msg("The video encoder is busy"),
  encoderUnavailable: msg("No compatible video encoder is available"),
  conversionFailed: msg("Video conversion failed"),
  receiverLost: msg("The TV did not respond"),
  accessDenied: msg("The provider denied access"),
  failed: msg("The cause could not be determined"),
};

const advice: Record<Problem, string> = {
  networkError: msg("Check your internet connection and try again."),
  sourceSlow: msg("Check the connection to the provider or try a faster source."),
  sourceUnavailable: msg("Refresh the sources and select another copy of this title."),
  bufferEmpty: msg("Pause briefly to refill the buffer. If it empties again, try a lower bitrate."),
  buffering: msg("Wait for playback to resume. If it keeps stopping, check the network."),
  waitingForTv: msg("Check the TV’s Wi-Fi and reconnect Cast if playback does not resume."),
  encoderBusy: msg("Stop another conversion or wait for an encoder to become free."),
  encoderUnavailable: msg("Choose H.264 video with AAC audio or use a server with an encoder."),
  conversionFailed: msg("Try 720p or choose a source that can play directly."),
  receiverLost: msg("Check that the TV is on the same network and reconnect Cast."),
  accessDenied: msg("Reconnect your provider account in Settings."),
  failed: msg("Retry playback and review the timeline if it stops again."),
};

const labels: Record<Milestone, string> = {
  ...problems, play: msg("Play pressed"), sourceSelected: msg("Source selected"),
  open: msg("Opening media"), loaded: msg("Media opened"), firstFrame: msg("First decoded frame"),
  cast: msg("Cast requested"), server: msg("Contacting server"), connect: msg("Connecting"),
  receiver: msg("Opening receiver"), preparing: msg("Preparing video"),
  remuxed: msg("First segments ready without video encoding"),
  encoded: msg("First encoded segments ready"), load: msg("Waiting for TV"),
  accepted: msg("TV accepted playback"), progress: msg("First reported TV progress"),
  paused: msg("Paused"), playing: msg("Playing"), reconnecting: msg("Reconnecting"),
  stopped: msg("Stopped"),
};

export function PlaybackAdvice({ problem }: { problem: Problem }) {
  return <div className="my-3 rounded-xl bg-accent/10 p-3 text-sm" role="status">
    <strong>{t(problems[problem])}</strong>
    <p className="mt-1">{t(advice[problem])}</p>
  </div>;
}

export function FailureAdvice({ error, showTimeline = false }: { error: unknown; showTimeline?: boolean }) {
  const points = showTimeline ? timeline() : [];
  return <>
    <PlaybackAdvice problem={classifyFailure(error)} />
    {points[0]?.event === "cast" && <Timeline points={points} />}
  </>;
}

export function Timeline({ points }: { points: Point[] }) {
  if (!points.length) return null;
  const starts: Partial<Record<Milestone, Milestone>> = {
    loaded: "open", receiver: "connect", encoded: "preparing", remuxed: "preparing",
  };
  const last = new Map<Milestone, number>();
  return <section className="my-3 text-sm">
    <h3 className="font-semibold">{t("Playback timeline")}</h3>
    <p className="my-2 text-xs text-muted">{t("Times are relative to the start. Steps can overlap.")}</p>
    <ol className="tabular-nums">
      {points.map(({ event, ms }, i) => {
        const from = starts[event];
        const start = from && last.get(from);
        last.set(event, ms);
        return <li key={i} className="flex items-baseline justify-between gap-2 border-t border-line py-1.5">
          <span>{t(labels[event])}{start != null &&
            <span className="block text-xs text-muted">{t("Step took {ms} ms", { ms: ms - start })}</span>}</span>
          <span className="whitespace-nowrap">{ms} ms</span>
        </li>;
      })}
    </ol>
    {points[0]?.event === "cast" && <p className="mt-2 text-xs text-muted">
      {t("Cast reports playback position. The TV does not report when it displays the first frame.")}
    </p>}
  </section>;
}

type State = Parameters<typeof waitingReason>[0];

function HealthPanel({ s, showTimeline }: { s?: State; showTimeline: boolean }) {
  useSyncExternalStore(subscribeHealth, healthRevision);
  const points = showTimeline ? timeline() : [];
  const last = points.at(-1)?.event;
  const reason = s ? waitingReason(s) : undefined;
  const slowSelection = points.some(p => p.event === "sourceSelected" && p.ms >= 3000);
  return <div className="pointer-events-auto">
    {reason ? <PlaybackAdvice problem={reason} /> : s
      ? <p>{s.paused ? t("Paused") : t("Playing")}</p>
      : last && last in problems && <PlaybackAdvice problem={last as Problem} />}
    {s?.cacheSeconds != null && <p className="my-2 text-sm text-muted">
      {t("Buffered video · {seconds} s", { seconds: s.cacheSeconds.toFixed(1) })}
    </p>}
    {s?.encoder?.firstMs != null && <p className="my-2 text-sm text-muted">
      {t("First video segment encoded on the server in {ms} ms", { ms: s.encoder.firstMs })}
    </p>}
    {slowSelection && <p className="my-2 text-sm">{t("Source selection took at least three seconds. Try a saved source to shorten startup.")}</p>}
    <Timeline points={points} />
    <div className="mt-4">
      <Toggle checked={startupTimes().active} onChange={setMeasuring} label={t("Measure stream and Cast startup")}
        description={t("Start measuring with the next Play or Cast. Turning this off clears all measurements. Review them in Settings → About.")} />
    </div>
  </div>;
}

export function PlaybackHealth({ s, compact = true, showTimeline = true }: { s?: State; compact?: boolean; showTimeline?: boolean }) {
  const [open, setOpen] = useState(false);
  const title = t("What’s happening with playback?");
  return <>
    {compact
      ? <IconButton icon={Activity} label={title} className="size-11 text-current" onClick={() => setOpen(true)} />
      : <Button icon={Activity} onClick={() => setOpen(true)}>{title}</Button>}
    {open && <Dialog open title={title} onClose={() => setOpen(false)}>
      <HealthPanel s={s} showTimeline={showTimeline} />
    </Dialog>}
  </>;
}
