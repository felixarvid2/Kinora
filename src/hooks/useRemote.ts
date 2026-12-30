import { useEffect, useRef } from "react";
import { useLocation } from "react-router";
import { isTv } from "@/lib/device";
import { begin, choices, focusOn, isLost, startRemote } from "@/lib/remote";

/** How long a page may take to show something to go to. */
const WAIT_MS = 4000;

const LOADING = '.animate-pulse, [aria-busy="true"]';

/** The link last pressed on each page, to come back to. */
const left = new Map<string, string>();

/** On a television: the arrows of the remote control move the focus, and every page starts with something in focus. */
export function useRemote() {
  const { pathname } = useLocation();
  const here = useRef(pathname);
  here.current = pathname;

  useEffect(() => {
    if (!isTv()) return;
    document.documentElement.classList.add("tv");
    const onClick = (e: MouseEvent) => {
      const link = (e.target as Element | null)?.closest?.("main a[href]");
      if (link) left.set(here.current, link.getAttribute("href")!);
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
    const from = Date.now();
    // Several times: a page that loads its list has only a few buttons at first.
    const timer = setInterval(() => {
      const main = document.querySelector("main");
      const over = Date.now() - from > WAIT_MS;
      if (main && isLost() && !document.querySelector("dialog[open]")) {
        const before = left.get(pathname);
        const same = before && choices(main).find((el) => el.getAttribute("href") === before);
        if (same) focusOn(same);
        else if (over || (!before && !main.querySelector(LOADING))) begin(main, !pathname.startsWith("/item/"));
      }
      // When the page has only a progress indicator, there may still
      // be nothing to focus after four seconds on a slow connection.
      if (!isLost() || (over && !main?.querySelector(LOADING))) clearInterval(timer);
    }, 150);
    return () => clearInterval(timer);
  }, [pathname]);
}
