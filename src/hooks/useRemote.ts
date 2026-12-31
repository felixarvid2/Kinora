import { useEffect, useRef } from "react";
import { useLocation } from "react-router";
import { isTv } from "@/lib/device";
import { begin, focusOn, isLost, openPanel, startRemote } from "@/lib/remote";

const LOADING = '.animate-pulse, [aria-busy="true"]';

type ReturnPoint = { href: string; top: number };

/** Let the grid render the old range before finding the poster. Avoid
 * polling and never take focus back from a user already navigating. */
export function restoreRemote(main: HTMLElement, before: ReturnPoint | undefined, list: boolean) {
  let frame = 0;
  let timeout = 0;
  let waiting = !!before;
  const stop = () => {
    observer.disconnect();
    cancelAnimationFrame(frame);
    window.clearTimeout(timeout);
  };
  const settle = () => {
    frame = 0;
    if (!isLost() || openPanel() || !main.isConnected) return stop();
    if (waiting && before) {
      const same = [...main.querySelectorAll<HTMLElement>("a[href], [data-tv-link]")]
        .find(el => (el.dataset.tvLink ?? el.getAttribute("href")) === before.href);
      if (same) {
        focusOn(same);
        return stop();
      }
      if (before.top && main.scrollTop !== before.top) main.scrollTop = before.top;
      return;
    }
    if (!main.querySelector(LOADING) && begin(main, list)) stop();
  };
  const schedule = () => {
    if (!frame) frame = requestAnimationFrame(settle);
  };
  const observer = new MutationObserver(schedule);
  observer.observe(main, { childList: true, subtree: true, attributes: true, attributeFilter: ["aria-busy", "disabled"] });
  timeout = window.setTimeout(() => {
    waiting = false;
    if (isLost() && !openPanel() && begin(main, list)) stop();
  }, 4000);
  schedule();
  return stop;
}

export function useRemote() {
  const { pathname } = useLocation();
  const here = useRef(pathname);
  here.current = pathname;
  const left = useRef(new Map<string, ReturnPoint>());

  useEffect(() => {
    if (!isTv()) return;
    document.documentElement.classList.add("tv");
    const onClick = (e: MouseEvent) => {
      const link = (e.target as Element | null)?.closest?.<HTMLElement>("main a[href], main [data-tv-link]");
      const href = link?.dataset.tvLink ?? link?.getAttribute("href");
      if (href && link) {
        const points = left.current;
        points.delete(here.current);
        if (points.size >= 24) points.delete(points.keys().next().value!);
        points.set(here.current, { href, top: link.closest("main")?.scrollTop ?? 0 });
      }
    };
    window.addEventListener("click", onClick, true);
    const stop = startRemote();
    return () => {
      document.documentElement.classList.remove("tv");
      window.removeEventListener("click", onClick, true);
      stop();
    };
  }, []);

  useEffect(() => {
    if (!isTv()) return;
    const main = document.querySelector("main");
    if (main) return restoreRemote(main, left.current.get(pathname), !pathname.startsWith("/item/"));
  }, [pathname]);
}
