import { useEffect, useRef, useState } from "react";
import { t } from "@/i18n";
import { formatTime } from "@/lib/format";
import { backend } from "@/services/backend";
import { cancelAutoplay, usePlayer } from "@/stores/player";
import type { ResumeReview } from "@/types/api";
import { Dialog } from "./Dialog";
import { Button } from "./ui";

// Kept above the route boundary. On Android opening the video can navigate
// from Streams to the player while the comparison is in progress.
export function ResumeDialog() {
  const review = usePlayer((state) => state.snapshot?.resumeReview);
  return review ? <ChoosePosition key={review.id} review={review} /> : null;
}

function ChoosePosition({ review }: { review: ResumeReview }) {
  const { id, saved, previousDuration, duration, suggested } = review;
  const [seconds, setSeconds] = useState(suggested);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  const max = Math.max(0, Math.ceil(duration) - 1);
  const difference = formatTime(Math.round(Math.abs(duration - previousDuration)));
  const adjust = (delta: number) => setSeconds((value) => Math.min(max, Math.max(0, value + delta)));

  async function resolve(value: number | null) {
    if (busy) return;
    setBusy(true);
    setError(false);
    if (value === null) cancelAutoplay();
    try {
      await backend.player({ type: "resolve_resume", id, seconds: value });
    } catch {
      setError(true);
      setBusy(false);
    }
  }

  return (
    <Dialog open title={t("Choose where to resume")} onClose={() => void resolve(null)}
      footer={<>
        <Button disabled={busy} variant="ghost" onClick={() => void resolve(null)}>{t("Cancel")}</Button>
        <Button disabled={busy} variant="primary" onClick={() => void resolve(seconds)}>
          {t("Continue at {time}", { time: formatTime(seconds) })}
        </Button>
      </>}>
      <p className="font-medium">
        {review.editionChanged ? t("This file is a different edition.")
          : review.chaptersChanged ? t("The chapters are different in this file.")
          : duration > previousDuration
          ? t("This version is {time} longer.", { time: difference })
          : t("This version is {time} shorter.", { time: difference })}
      </p>
      <p className="mt-1 text-sm text-muted">
        {t("You watched {position} of {total}. The suggested time uses the same percentage of this version.", {
          position: formatTime(saved), total: formatTime(previousDuration),
        })}
      </p>
      <div className="mt-4 flex flex-wrap gap-2">
        <Button disabled={busy} onClick={() => setSeconds(suggested)}>
          {t("Suggested · {time}", { time: formatTime(suggested) })}
        </Button>
        {saved < duration && <Button disabled={busy} onClick={() => setSeconds(Math.floor(saved))}>
          {t("Saved · {time}", { time: formatTime(saved) })}
        </Button>}
      </div>
      <ScenePreview id={id} seconds={seconds} />
      <div className="mt-5 flex items-center justify-between gap-2 tabular-nums">
        <Button disabled={busy || seconds <= 0} onClick={() => adjust(-10)}>−10 s</Button>
        <output className="text-sm">{formatTime(seconds)} / {formatTime(duration)}</output>
        <Button disabled={busy || seconds >= max} onClick={() => adjust(10)}>+10 s</Button>
      </div>
      <input type="range" min={0} max={max} step={1} value={seconds} disabled={busy}
        aria-label={t("Resume position")} aria-valuetext={formatTime(seconds)}
        onChange={(e) => setSeconds(e.currentTarget.valueAsNumber)} className="mt-2 h-8 w-full accent-accent" />
      {error && <p role="alert" className="text-sm text-danger">{t("Could not change the position. Try again or cancel.")}</p>}
    </Dialog>
  );
}

// On demand only. Stick to a single frame and fetch it again after scrubbing
// stops. The native command verifies the review ID and never seeks mpv.
function ScenePreview({ id, seconds }: { id: number; seconds: number }) {
  const location = usePlayer(p => p.snapshot?.location);
  const [enabled, setEnabled] = useState(false);
  const pending = useRef<Promise<ArrayBuffer> | null>(null);
  const [frame, setFrame] = useState<{ at: number; url?: string }>();
  useEffect(() => {
    if (!enabled || !location) return;
    let active = true;
    let url: string | undefined;
    const timer = setTimeout(async () => {
      try {
        // The native decoder is single-flight. If the slider moves during
        // a slow read, only the newest request should run after it.
        await pending.current?.catch(() => undefined);
        if (!active) return;
        pending.current = backend.playbackSample(location, { kind: "scene", review: id, seconds });
        const bytes = await pending.current;
        if (!active) return;
        if (bytes?.byteLength) url = URL.createObjectURL(new Blob([bytes], { type: "image/jpeg" }));
      } catch { /* The slider remains available on unsupported sources. */ }
      if (active) setFrame({ at: seconds, url });
    }, 350);
    return () => {
      clearTimeout(timer);
      active = false;
      if (url) URL.revokeObjectURL(url);
    };
  }, [enabled, location, id, seconds]);
  if (!location) return null;
  return <div className="mt-3 text-center text-sm text-muted">
    {!enabled ? <Button onClick={() => setEnabled(true)}>{t("Preview scene")}</Button>
      : frame?.at !== seconds ? <span role="status">{t("Loading scene…")}</span>
      : frame.url ? <img className="mx-auto max-h-36 max-w-full rounded-lg" src={frame.url}
        alt={t("Scene at {time}", { time: formatTime(seconds) })} />
      : <p role="status">{t("Preview unavailable for this source.")}</p>}
  </div>;
}
