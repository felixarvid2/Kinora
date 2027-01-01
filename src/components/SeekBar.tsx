import { backend } from "@/services/backend";
import { usePlayer } from "@/stores/player";
import { useEffect, useRef, useState } from "react";
import { formatTime } from "@/lib/format";
import { t } from "@/i18n";
import type { Chapter } from "@/types/api";

/** Seek bar with chapter ticks, A-B loop range and a hover time preview. */
export function SeekBar({
  position,
  preview,
  duration,
  chapters = [],
  loopA,
  loopB,
  onSeek,
}: {
  position: number;
  preview?: number | null;
  duration: number | null;
  chapters?: Chapter[];
  loopA?: number | null;
  loopB?: number | null;
  onSeek: (seconds: number) => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [hover, setHover] = useState<number | null>(null);
  const [drag, setDrag] = useState<number | null>(null);
  const total = duration && duration > 0 ? duration : 0;
  const shown = drag ?? position;
  const time = drag ?? hover ?? (preview != null ? Math.min(preview, total) : null);
  const pct = (time: number) => (total ? `${Math.min(100, Math.max(0, (time / total) * 100))}%` : "0%");

  const timeAt = (clientX: number) => {
    const r = ref.current?.getBoundingClientRect();
    if (!r || !total) return 0;
    return Math.min(total, Math.max(0, ((clientX - r.left) / r.width) * total));
  };

  return (
    <div className="flex items-center gap-3 text-xs tabular-nums text-muted">
      <span className="w-14 text-right">{formatTime(shown)}</span>
      <div
        ref={ref}
        role="slider"
        tabIndex={0}
        aria-label={t("Seek")}
        aria-valuemin={0}
        aria-valuemax={Math.round(total)}
        aria-valuenow={Math.round(shown)}
        aria-valuetext={t("{position} of {duration}", { position: formatTime(shown), duration: formatTime(total) })}
        className="group relative h-5 flex-1 touch:h-9 cursor-pointer touch-none"
        onPointerMove={(e) => {
          setHover(timeAt(e.clientX));
          if (drag !== null) setDrag(timeAt(e.clientX));
        }}
        onPointerLeave={() => setHover(null)}
        onPointerDown={(e) => {
          e.currentTarget.setPointerCapture(e.pointerId);
          setDrag(timeAt(e.clientX));
        }}
        onPointerUp={(e) => {
          if (drag !== null) onSeek(timeAt(e.clientX));
          setDrag(null);
        }}
        // The arrow keys seek everywhere while something plays (see
        // `usePlayerShortcuts`); a handler here would seek twice.
      >
        <div className="absolute top-1/2 right-0 left-0 h-1 -translate-y-1/2 overflow-hidden rounded-full bg-surface-3 transition-[height] group-hover:h-1.5 touch:h-1.5">
          {loopA != null && (
            <div
              className="absolute inset-y-0 bg-accent/30"
              style={{ left: pct(loopA), width: loopB != null ? `calc(${pct(loopB)} - ${pct(loopA)})` : "2px" }}
            />
          )}
          <div className="accent-gradient absolute inset-y-0 left-0" style={{ width: pct(shown) }} />
        </div>
        {chapters.slice(1).map((c) => (
          <div
            key={c.time}
            className="absolute top-1/2 h-2.5 w-0.5 -translate-y-1/2 rounded bg-bg/80"
            style={{ left: pct(c.time) }}
            title={c.title ?? undefined}
          />
        ))}
        <div
          className="absolute top-1/2 size-3.5 -translate-x-1/2 -translate-y-1/2 scale-0 rounded-full bg-white shadow transition-transform group-hover:scale-100 touch:scale-100"
          style={{ left: pct(shown) }}
        />
        {time !== null && total > 0 && (
          <div
            className="pointer-events-none absolute bottom-full -translate-x-1/2 rounded-md bg-surface-3 px-2 py-0.5 text-[11px] text-fg"
            style={{ left: "clamp(36px, " + pct(time) + ", 100% - 36px)" }}
          >
            <SeekFrame seconds={Math.floor(time)} />
            {formatTime(time)}
            {chapterAt(chapters, time) && <span className="ml-1.5 text-muted">{chapterAt(chapters, time)}</span>}
          </div>
        )}
      </div>
      <span className="w-14">{formatTime(total)}</span>
    </div>
  );
}

function chapterAt(chapters: Chapter[], time: number): string | null {
  let current: Chapter | undefined;
  for (const c of chapters) if (c.time <= time) current = c;
  return current?.title ?? null;
}

export function SeekFrame({ seconds }: { seconds: number }) {
  const location = usePlayer(s => s.snapshot?.location);
  const [url, setUrl] = useState<string>();
  const pending = useRef<ReturnType<typeof backend.playbackSample> | null>(null);
  useEffect(() => {
    setUrl(undefined);
    if (!location) return;
    let active = true;
    let image: string | undefined;
    const timer = setTimeout(async () => {
      try {
        await pending.current?.catch(() => undefined);
        if (!active) return;
        pending.current = backend.playbackSample(location, {kind:"seek", seconds});
        const bytes = await pending.current;
        if (active && bytes?.byteLength) {
          image = URL.createObjectURL(new Blob([bytes], {type:"image/jpeg"}));
          setUrl(image);
        }
      } catch { /* The timestamp is still available. */ }
    }, 220);
    return () => {
      active = false;
      clearTimeout(timer);
      if (image) URL.revokeObjectURL(image);
    };
  }, [location, seconds]);
  return url ? <img alt="" className="my-1 w-36 max-w-none rounded" src={url} /> : null;
}
