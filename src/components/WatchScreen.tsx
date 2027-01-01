import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { useLocation, useNavigate } from "react-router";
import clsx from "clsx";
import { ArrowLeft, Camera, LoaderCircle, Pause, Play, RotateCcw, RotateCw, SkipBack, SkipForward, SlidersHorizontal } from "lucide-react";
import { usePlayer } from "@/stores/player";
import { takeScreenshot } from "@/hooks/usePlayerShortcuts";
import type { PlaybackSnapshot } from "@/types/api";
import { t } from "@/i18n";
import { AudioMenu, QueueMenu, SpeedMenu, SubtitleMenu } from "./PlayerControls";
import { PlaybackHealth } from "@/components/PlaybackHealth";
import { ScreenHandoff } from "@/components/ScreenHandoff";
import { CastButton } from "./CastButton";
import { Dialog } from "./Dialog";
import { formatTime } from "@/lib/format";
import { SeekBar, SeekFrame } from "./SeekBar";
import { SkipSegment } from "./SkipSegment";
import { IconButton } from "./ui";
import { useBack } from "@/lib/back";
import { isTv } from "@/lib/device";
import { focusOn, isLost, onRemote, openPanel } from "@/lib/remote";

/** How long the controls stay after the last touch. */
const HIDE_AFTER = 3500;
/** Two taps within this time are a double tap. */
const DOUBLE_TAP = 280;

/**
 * The film on a phone. The video is drawn under the page, which is
 * see-through here; a tap shows the controls, a double tap on a side skips
 * ten seconds. `children` are the panels for the settings of the film.
 */
export function WatchScreen({ s, title, subtitle, stallAction, children }: { stallAction?: ReactNode; s: PlaybackSnapshot; title: string; subtitle?: string | null; children: ReactNode }) {
  const send = usePlayer((p) => p.send);
  const queue = usePlayer((p) => p.queue);
  const navigate = useNavigate();
  // The page the app opened on has nothing before it.
  const first = useLocation().key === "default";
  const [shown, setShown] = useState(true);
  const [panel, setPanel] = useState(false);
  const stalled = !!stallAction && (s.checkingResume || (s.buffering && !s.paused));
  const [showAction, setShowAction] = useState(false);
  useEffect(() => {
    setShowAction(false);
    if (!stalled) return;
    const timeout = setTimeout(() => setShowAction(true), 3000);
    return () => clearTimeout(timeout);
  }, [stalled, s.location]);
  const [skipped, setSkipped] = useState<{ side: "left" | "right"; seconds: number } | null>(null);
  const root = useRef<HTMLDivElement>(null);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const tap = useRef<{ at: number; side: string; single?: ReturnType<typeof setTimeout> }>({ at: 0, side: "" });

  useLayoutEffect(() => {
    document.documentElement.classList.add("watching");
    return () => document.documentElement.classList.remove("watching");
  }, []);

  // Even when a film was the first page, Back can minimise it into Home.
  const back = () => first ? navigate("/", { replace: true }) : navigate(-1);
  useBack(first && !isTv(), back);

  // Away again after a while, but not under a finger that is choosing.
  const hideLater = useCallback(() => {
    clearTimeout(timer.current);
    timer.current = setTimeout(function hide() {
      if (document.querySelector('[role="dialog"], dialog[open]')) timer.current = setTimeout(hide, 1000);
      else setShown(false);
    }, HIDE_AFTER);
  }, []);
  useEffect(() => {
    if (shown && !s.paused) hideLater();
    else clearTimeout(timer.current);
    return () => clearTimeout(timer.current);
  }, [shown, s.paused, hideLater]);
  useEffect(() => {
    if (!skipped) return;
    const gone = setTimeout(() => setSkipped(null), 700);
    return () => clearTimeout(gone);
  }, [skipped]);

  const [preview, setPreview] = useState<number | null>(null);
  useEffect(() => {
    if (preview === null) return;
    const timer = setTimeout(() => setPreview(null), 2200);
    return () => clearTimeout(timer);
  }, [preview]);
  const skip = useCallback((step: -10 | 10) => {
    const side = step < 0 ? "left" : "right";
    void send({ type: "seek_by", seconds: step });
    setSkipped((b) => ({ side, seconds: (b?.side === side ? b.seconds : 0) + 10 }));
  }, [send]);

  const onTap = (e: React.MouseEvent) => {
    const x = e.clientX / window.innerWidth;
    const side = x < 0.35 ? "left" : x > 0.65 ? "right" : "";
    const now = e.timeStamp;
    const again = now - tap.current.at < DOUBLE_TAP || (skipped && skipped.side === side);
    clearTimeout(tap.current.single);
    if (again && side && (tap.current.side === side || skipped)) {
      skip(side === "left" ? -10 : 10);
      tap.current = { at: now, side };
      return;
    }
    // A tap in the middle has nothing to wait for.
    const single = side ? setTimeout(() => setShown((v) => !v), DOUBLE_TAP) : undefined;
    if (!side) setShown((v) => !v);
    tap.current = { at: now, side, single };
  };

  // OK follows the visible intro/credits button even after the controls hide.
  // With controls open, keep any other button the viewer navigated to.
  const playButton = useRef<HTMLButtonElement>(null);
  const [skipButton, setSkipButton] = useState<HTMLButtonElement | null>(null);
  const tv = isTv();
  useEffect(() => {
    if (!tv) return;
    return onRemote((key, repeat) => {
      // Holding OK across a seek must not pause when the skip prompt disappears.
      if (key === "Enter" && repeat && (!shown || document.activeElement === playButton.current || document.activeElement === skipButton)) return true;
      const step = key === "ArrowLeft" ? -10 : key === "ArrowRight" ? 10 : null;
      if (!shown) {
        if (key === "Enter" && skipButton) {
          skipButton.click();
          return true;
        }
        if (key === "Enter" && document.activeElement?.hasAttribute("data-cancel-autoplay")) return false;
        if (step) {
          setPreview(Math.max(0, s.position + step));
          skip(step);
        }
        else setShown(true);
        if (key === "Enter") void send({ type: "toggle_pause" });
        return true;
      }
      if (!s.paused) hideLater();
      if (step && document.activeElement?.getAttribute("role") === "slider") {
        setPreview(Math.max(0, s.position + step));
        skip(step);
        return true;
      }
      return false;
    });
  }, [tv, shown, s.paused, s.position, send, skip, hideLater, skipButton]);
  useEffect(() => {
    if (!tv || !shown || !playButton.current || openPanel()) return;
    if (isLost(root.current ?? document) || document.activeElement === playButton.current) {
      focusOn(skipButton ?? playButton.current);
    }
  }, [tv, shown, skipButton]);
  // Back puts the controls away first, while the film runs.
  useBack(tv && shown && !s.paused, () => setShown(false));

  const inQueue = (queue?.entries.length ?? 0) > 1;
  const round = "size-14 rounded-full! bg-black/45 text-white hover:bg-black/60 hover:text-white";
  return (
    <div ref={root} data-watching className="fixed inset-0 z-30 text-white">
      <button
        type="button"
        aria-label={shown ? t("Hide the controls") : t("Show the controls")}
        data-no-remote
        className="absolute inset-0 size-full cursor-default outline-none"
        onClick={onTap}
      />
      {!shown && preview !== null && (
        <div className="pointer-events-none absolute bottom-8 left-1/2 -translate-x-1/2 rounded-lg bg-black/70 p-2 text-center">
          <SeekFrame seconds={Math.floor(preview)} />
          {formatTime(preview)}
        </div>
      )}
      {skipped && (
        <div className={clsx("pointer-events-none absolute top-1/2 -translate-y-1/2 rounded-full bg-black/55 px-5 py-3 text-base font-semibold tabular-nums", skipped.side === "left" ? "left-[12%]" : "right-[12%]")}>
          {skipped.side === "left" ? "−" : "+"}{skipped.seconds} s
        </div>
      )}
      {stalled && showAction && !panel && (
        <div className="absolute left-1/2 top-1/2 z-10 mt-7 w-max max-w-[90%] -translate-x-1/2 text-center">{stallAction}</div>
      )}
      {s.buffering && (
        <LoaderCircle size={44} aria-label={t("Buffering")} className={clsx("pointer-events-none absolute top-1/2 left-1/2 -mt-[22px] -ml-[22px] animate-spin", shown && "hidden")} />
      )}
      {shown && (
        <div className="pointer-events-none absolute inset-0 flex flex-col justify-between [&_button]:pointer-events-auto [&_[role=slider]]:pointer-events-auto" onPointerDown={hideLater}>
          <div className="flex items-center gap-2 bg-gradient-to-b from-black/75 to-transparent px-3 pt-2 pb-8">
            <IconButton icon={ArrowLeft} size={24} className="size-12 text-white" label={t("Back")} onClick={back} />
            <div className="min-w-0 flex-1">
              <h1 className="truncate text-base font-semibold">{title}</h1>
              {subtitle && <p className="truncate text-xs text-white/75">{subtitle}</p>}
            </div>
            <PlaybackHealth s={s} /><ScreenHandoff s={s} /><CastButton key={s.location} s={s} />
          </div>
          <div className="flex items-center justify-center gap-4">
            {inQueue && <IconButton icon={SkipBack} size={24} className={round} label={t("Previous")} onClick={() => void usePlayer.getState().previous()} />}
            <IconButton icon={RotateCcw} size={24} className={round} label={t("Back 10 seconds")} onClick={() => send({ type: "seek_by", seconds: -10 })} />
            <button
              ref={playButton}
              type="button"
              aria-label={s.paused ? t("Play") : t("Pause")}
              onClick={() => send({ type: "toggle_pause" })}
              className="accent-gradient flex size-18 items-center justify-center rounded-full active:scale-95"
            >
              {s.buffering && !s.paused ? <LoaderCircle size={32} className="animate-spin" /> : s.paused ? <Play size={32} fill="currentColor" className="ml-1" /> : <Pause size={32} fill="currentColor" />}
            </button>
            <IconButton icon={RotateCw} size={24} className={round} label={t("Forward 10 seconds")} onClick={() => send({ type: "seek_by", seconds: 10 })} />
            {inQueue && <IconButton icon={SkipForward} size={24} className={round} label={t("Next")} disabled={!queue?.hasNext} onClick={() => void usePlayer.getState().queueCommand({ type: "next" })} />}
          </div>
          <div className="bg-gradient-to-t from-black/80 to-transparent px-3 pt-10 pb-2">
            <SeekBar preview={preview} position={s.position} duration={s.duration} chapters={s.chapters} loopA={s.abLoopA} loopB={s.abLoopB} onSeek={(seconds) => send({ type: "seek_to", seconds })} />
            <div className="flex items-center justify-end gap-1 [&>div>button]:text-white [&>button]:text-white">
              <QueueMenu />
              <SpeedMenu s={s} />
              <AudioMenu s={s} />
              <SubtitleMenu s={s} />
              <IconButton icon={Camera} label={t("Screenshot")} onClick={() => void takeScreenshot()} />
              <IconButton icon={SlidersHorizontal} label={t("Picture, sound and chapters")} onClick={() => setPanel(true)} />
            </div>
          </div>
        </div>
      )}
      <SkipSegment ref={tv ? setSkipButton : undefined} s={s} controls={shown} className={clsx("absolute right-4", shown ? "bottom-24" : "bottom-5")} />
      <Dialog open={panel} title={t("Picture, sound and chapters")} onClose={() => setPanel(false)}>
        <div className="flex flex-col gap-4">{children}</div>
      </Dialog>
    </div>
  );
}
