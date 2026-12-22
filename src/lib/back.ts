// Android's back button closes what is open (a menu, a dialog) before it
// leaves the page. `MainActivity.kt` calls `window.__kinoraBack()` and goes
// back in the history itself when that returns false.

import { useEffect, useRef } from "react";

const open: (() => void)[] = [];

declare global {
  interface Window {
    __kinoraBack?: () => boolean;
  }
}

/** Close the last thing opened. False when nothing is open. */
export function goBack(): boolean {
  const close = open.at(-1);
  close?.();
  return !!close;
}

if (typeof window !== "undefined") window.__kinoraBack = goBack;

/** While `active`, the back button calls `close`. */
export function useBack(active: boolean, close: () => void) {
  const latest = useRef(close);
  latest.current = close;
  useEffect(() => {
    if (!active) return;
    const entry = () => latest.current();
    open.push(entry);
    return () => {
      open.splice(open.indexOf(entry), 1);
    };
  }, [active]);
}
