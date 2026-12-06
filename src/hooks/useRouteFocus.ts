import { useEffect, useRef, useState } from "react";
import { useLocation } from "react-router";

/** How long to wait for a page's heading (pages that load data draw it later). */
const WAIT_MS = 3000;

/** The document's title, which screen readers give as the page's name. */
export function pageTitle(heading: string | null | undefined): string {
  const text = heading?.trim();
  return text ? `${text} – Kinora` : "Kinora";
}

/**
 * Whether going from one path to another counts as opening a new page. The
 * settings sections are tabs within one page, and only the query changes as
 * the sidebar search is typed.
 */
export function isNewPage(from: string, to: string): boolean {
  return pageKey(from) !== pageKey(to);
}

/**
 * One key per page, for the content area: it is made anew for each page, so
 * screen readers (which keep the names they have read; WebKitGTK does not
 * tell them of a change) get the new page's name.
 */
export function pageKey(pathname: string): string {
  return pathname === "/settings" || pathname.startsWith("/settings/") ? "/settings" : pathname;
}

/**
 * After a move to another page the document's title and the content
 * landmark's name follow the page's main heading, and the page's name is
 * returned for a polite live region, so a screen reader can say which page
 * opened. Focus stays where it is when it is still on something in view, such
 * as the sidebar link the user pressed or the search box being typed in. When
 * it was on something the old page took with it, it goes to the content
 * landmark, so Tab continues from the top of the page rather than the top of
 * the window, and Orca says the page's name ("Settings landmark").
 */
export function useRouteFocus(): string {
  const { pathname } = useLocation();
  const previous = useRef<string | null>(null);
  const [announcement, setAnnouncement] = useState("");

  useEffect(() => {
    const from = previous.current;
    previous.current = pathname;
    let cancelled = false;
    let observer: MutationObserver | undefined;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const main = document.querySelector("main");
    const heading = () => main?.querySelector<HTMLElement>("h1") ?? null;

    const settle = (h: HTMLElement) => {
      observer?.disconnect();
      clearTimeout(timer);
      const name = (h.dataset.pageName ?? h.textContent ?? "").trim();
      document.title = pageTitle(name);
      // The content landmark carries the page's name, which Orca reads when
      // it takes focus (it says nothing for a focused heading in WebKitGTK).
      if (name) main?.setAttribute("aria-label", name);
      else main?.removeAttribute("aria-label");
      // The first page is not a move; nor is a change of section or query.
      if (from === null || !isNewPage(from, pathname)) return;
      setAnnouncement(name);
      const active = document.activeElement;
      const lost = !active || active === document.body || !active.isConnected;
      if (!lost || !main) return;
      main.setAttribute("tabindex", "-1");
      main.focus({ preventScroll: true });
    };

    const found = heading();
    if (found) {
      settle(found);
    } else if (main) {
      observer = new MutationObserver(() => {
        const h = heading();
        if (h && !cancelled) settle(h);
      });
      observer.observe(main, { childList: true, subtree: true });
      timer = setTimeout(() => {
        observer?.disconnect();
        if (!cancelled) document.title = pageTitle(null);
      }, WAIT_MS);
    }
    return () => {
      cancelled = true;
      observer?.disconnect();
      clearTimeout(timer);
    };
  }, [pathname]);

  return announcement;
}
