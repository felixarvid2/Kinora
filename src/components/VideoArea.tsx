import { useEffect, useRef, useState } from "react";
import { backend, inTauri } from "@/services/backend";

/**
 * Where embedded video shows (Linux under X11). A native window that mpv
 * draws into follows this box; it sits above the page, so it is clipped to
 * the scrolling content (never over the sidebar) and hidden while a menu,
 * popover or dialog is open, which it would otherwise cover.
 */
export function VideoArea({ aspect }: { aspect: number }) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    let frame = 0;
    let last = "";
    const send = (area: { x: number; y: number; width: number; height: number } | null) => {
      const key = JSON.stringify(area);
      if (key === last) return;
      last = key;
      void backend.setVideoArea(area).catch(() => {});
    };
    const update = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        if (document.querySelector(COVERS)) return send(null);
        const r = el.getBoundingClientRect();
        const box = scrollParent(el)?.getBoundingClientRect() ?? { left: 0, top: 0, right: innerWidth, bottom: innerHeight };
        const left = Math.max(r.left, box.left, 0);
        const top = Math.max(r.top, box.top, 0);
        const right = Math.min(r.right, box.right, innerWidth);
        const bottom = Math.min(r.bottom, box.bottom, innerHeight);
        if (right - left < 2 || bottom - top < 2) return send(null);
        send({ x: left, y: top, width: right - left, height: bottom - top });
      });
    };
    const resize = new ResizeObserver(update);
    resize.observe(el);
    resize.observe(document.body);
    const changes = new MutationObserver(update);
    changes.observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ["open", "role"] });
    addEventListener("resize", update);
    addEventListener("scroll", update, true);
    update();
    return () => {
      cancelAnimationFrame(frame);
      resize.disconnect();
      changes.disconnect();
      removeEventListener("resize", update);
      removeEventListener("scroll", update, true);
      void backend.setVideoArea(null).catch(() => {});
    };
  }, []);
  return (
    <div
      ref={ref}
      data-video-area
      aria-hidden
      className="mx-auto w-full overflow-hidden rounded-2xl bg-black"
      style={{ aspectRatio: String(aspect), maxHeight: "65vh" }}
    />
  );
}

/** What the video window must not cover. */
const COVERS = '[role="dialog"], [role="menu"], [role="listbox"], dialog[open]';

function scrollParent(el: HTMLElement): HTMLElement | null {
  for (let p = el.parentElement; p; p = p.parentElement) {
    const { overflowY } = getComputedStyle(p);
    if (overflowY === "auto" || overflowY === "scroll") return p;
  }
  return null;
}

let available: Promise<boolean> | undefined;

/** Whether embedded video can show in this window (asked once). */
export function useVideoAreaAvailable(): boolean {
  const [ok, setOk] = useState(false);
  useEffect(() => {
    if (!inTauri()) return;
    available ??= backend.videoAreaAvailable().catch(() => false);
    let live = true;
    void available.then((v) => live && setOk(v));
    return () => {
      live = false;
    };
  }, []);
  return ok;
}
