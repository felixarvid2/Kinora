// What kind of device the page runs on.

import { useSyncExternalStore } from "react";

/** The Android app (or a browser that says it is on Android, for the preview). */
export function isAndroid(): boolean {
  return /\bAndroid\b/.test(navigator.userAgent);
}

declare global {
  interface Window {
    /** Set by the Android app before the page starts. */
    __KINORA_TV__?: boolean;
    /** A native Linux desktop that can install Kinora's amd64 package. */
    __KINORA_DEB__?: boolean;
  }
}

export function hasAppUpdates(): boolean {
  return isAndroid() || window.__KINORA_DEB__ === true;
}

/** A television: no touchscreen and no pointer, only a remote control. */
export function isTv(): boolean {
  return window.__KINORA_TV__ === true;
}

/** The same condition as the `phone:` variant in `styles/index.css`. */
const PHONE = "(max-width: 767px), (max-height: 499px)";

const query = () => (typeof window.matchMedia === "function" ? window.matchMedia(PHONE) : null);

function subscribe(changed: () => void): () => void {
  const q = query();
  q?.addEventListener("change", changed);
  return () => q?.removeEventListener("change", changed);
}

/** Whether the window is as small as a phone's, upright or on its side. */
export function usePhone(): boolean {
  return useSyncExternalStore(subscribe, () => query()?.matches ?? false);
}
