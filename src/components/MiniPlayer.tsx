import { useShallow } from "zustand/react/shallow";
import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import { useNavigate } from "react-router";
import { Maximize2, X } from "lucide-react";
import { t } from "@/i18n";
import { isTv } from "@/lib/device";
import { backend } from "@/services/backend";
import { isActive, usePlayer } from "@/stores/player";

type Point = { x: number; y: number };
type Box = Point & { width: number; height: number };

const clamp = (n: number) => Math.min(1, Math.max(0, n));

/** Keep the same relative position when the phone turns or the keyboard opens. */
function frame(bounds: DOMRect, aspect: number, position: Point) {
  const gap = 12;
  const w = Math.max(1, bounds.width - 2 * gap);
  const h = Math.max(1, bounds.height - 2 * gap);
  const width = Math.min(w * 0.86, 380, h * 0.44 * aspect);
  const height = width / aspect;
  const dx = w - width;
  const dy = h - height;
  const x = bounds.left + gap + position.x * dx;
  const y = bounds.top + gap + position.y * dy;
  return { box: { x, y, width, height }, dx, dy };
}

// The native video is below the WebView. Cut a rounded window through the
// whole page, including any artwork or text behind the moving player.
function cutout({ x, y, width, height }: Box) {
  const r = Math.min(14, width / 2, height / 2);
  const right = x + width;
  const bottom = y + height;
  return `path(evenodd, "M0 0 H${innerWidth} V${innerHeight} H0 Z
    M${x + r} ${y} H${right - r} Q${right} ${y} ${right} ${y + r}
    V${bottom - r} Q${right} ${bottom} ${right - r} ${bottom}
    H${x + r} Q${x} ${bottom} ${x} ${bottom - r}
    V${y + r} Q${x} ${y} ${x + r} ${y} Z")`.replaceAll("\n", " ");
}

type Page = RefObject<HTMLDivElement | null>;

/** One owner for screen orientation, wake lock and Android PiP across routes. */
export function AndroidVideo({ page, fullscreen }: { page: Page; fullscreen: boolean }) {
  const video = usePlayer(useShallow(({ snapshot: s }) =>
    isActive(s) && s.hasVideo && !s.castDevice && (fullscreen || !isTv())
      ? { width: s.width, height: s.height, paused: s.paused }
      : null,
  ));
  const on = !!video && fullscreen;
  const width = video?.width ?? 0;
  const height = video?.height ?? 0;
  const playing = !!video && !video.paused;

  useLayoutEffect(() => {
    void backend.watching(on, width, height, playing).catch(() => {});
  }, [on, width, height, playing]);
  useLayoutEffect(() => () => {
    void backend.watching(false, 0, 0, false).catch(() => {});
  }, []);

  if (!video || fullscreen) return null;
  const aspect = width && height ? width / height : 16 / 9;
  return <MiniPlayer page={page} aspect={Math.min(2.39, Math.max(0.56, aspect))} />;
}

function MiniPlayer({ page, aspect }: { page: Page; aspect: number }) {
  const navigate = useNavigate();
  const [position, setPosition] = useState({ x: 1, y: 1 });
  const [bounds, setBounds] = useState<DOMRect>();
  const drag = useRef<{ start: Point; origin: Point; moved: boolean } | null>(null);
  const { box, dx, dy } = frame(bounds ?? new DOMRect(), aspect, position);
  const { x, y, width, height } = box;

  useLayoutEffect(() => {
    const shell = page.current!;
    const content = shell.querySelector("main")!.parentElement!;
    const measure = () => setBounds(shell.querySelector("main")!.getBoundingClientRect());
    measure();
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(measure);
    observer?.observe(content);
    observer?.observe(shell.querySelector("main")!);
    // The WebView and the SurfaceView may settle in different frames
    // when leaving landscape or Android's picture-in-picture window.
    let settled: ReturnType<typeof setTimeout>;
    const resize = () => {
      measure();
      clearTimeout(settled);
      settled = setTimeout(measure, 250);
    };
    window.addEventListener("resize", resize);
    window.visualViewport?.addEventListener("resize", resize);
    document.documentElement.classList.add("mini-video");
    return () => {
      observer?.disconnect();
      clearTimeout(settled);
      window.removeEventListener("resize", resize);
      window.visualViewport?.removeEventListener("resize", resize);
      shell.style.removeProperty("--mini-clip");
      document.documentElement.classList.remove("mini-video");
      void backend.setVideoArea(null).catch(() => {});
    };
  }, [page]);

  // A landscape keyboard can leave less room than the two touch targets.
  const visible = width >= 96 && height >= 52;
  useLayoutEffect(() => {
    if (!visible) {
      page.current!.style.removeProperty("--mini-clip");
      return;
    }
    page.current!.style.setProperty("--mini-clip", cutout({ x, y, width, height }));
    // Physical pixels relative to the WebView. Android adds the system insets.
    const px = (value: number) => Math.round(value * devicePixelRatio);
    void backend.setVideoArea({ x: px(x), y: px(y), width: px(width), height: px(height) }).catch(() => {});
  }, [page, bounds, x, y, width, height, visible]);

  if (!visible) return null;
  return (
    <div data-mini-player className="fixed z-20 rounded-[14px] shadow-xl ring-1 ring-white/20" style={{ left: x, top: y, width, height }}>
      <button
        type="button"
        className="absolute inset-0 touch-none rounded-[14px] text-white"
        aria-label={t("Open full screen")}
        onPointerDown={(e) => {
          if (!e.isPrimary || e.button !== 0) return;
          e.currentTarget.setPointerCapture(e.pointerId);
          drag.current = { start: { x: e.clientX, y: e.clientY }, origin: position, moved: false };
        }}
        onPointerMove={(e) => {
          const d = drag.current;
          if (!d || !e.currentTarget.hasPointerCapture(e.pointerId)) return;
          const mx = e.clientX - d.start.x;
          const my = e.clientY - d.start.y;
          if (!d.moved && Math.hypot(mx, my) < 6) return;
          d.moved = true;
          setPosition({ x: dx ? clamp(d.origin.x + mx / dx) : 1, y: dy ? clamp(d.origin.y + my / dy) : 1 });
        }}
        onPointerCancel={() => { drag.current = null; }}
        onClick={(e) => {
          if (!e.detail || !drag.current?.moved) navigate("/player");
          drag.current = null;
        }}
      >
        <Maximize2 className="absolute top-2 left-2 size-8 rounded-full bg-black/55 p-2" />
      </button>
      <button
        type="button"
        className="absolute top-0 right-0 grid size-12 place-items-center text-white"
        aria-label={t("Stop video")}
        onClick={() => void usePlayer.getState().send({ type: "stop" })}
      >
        <X className="size-8 rounded-full bg-black/55 p-1.5" />
      </button>
    </div>
  );
}
