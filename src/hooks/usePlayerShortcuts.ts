import { useEffect } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { backend, inTauri, pickMediaFile } from "@/services/backend";
import { findShortcut, keyOf } from "@/lib/shortcuts";
import { isActive, usePlayer } from "@/stores/player";
import { useSettings } from "@/stores/settings";
import { toast } from "@/stores/toasts";

/** Toggle fullscreen for wherever the video is shown. */
export async function toggleFullscreen() {
  const s = usePlayer.getState().snapshot;
  const surface = useSettings.getState().settings?.playback.video_surface ?? "window";
  if (surface === "window" && isActive(s) && s.hasVideo) {
    await usePlayer.getState().send({ type: "set_fullscreen", fullscreen: !s.fullscreen });
  } else if (inTauri()) {
    const w = getCurrentWindow();
    await w.setFullscreen(!(await w.isFullscreen()));
  }
}

export async function takeScreenshot() {
  try {
    const path = await backend.playerScreenshot(true);
    toast.success(`Screenshot saved to ${path}`);
  } catch (e) {
    toast.error((e as Error).message);
  }
}

export async function openFileDialog() {
  const path = await pickMediaFile();
  if (path) await usePlayer.getState().open(path);
}

/** The search box in the sidebar. */
export const SEARCH_BOX_ID = "search-all-libraries";

/** Global keyboard shortcuts, all from the table in `lib/shortcuts.ts`. Ignored while typing in a text field. */
export function usePlayerShortcuts() {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (usePlayer.getState().audioReview || usePlayer.getState().snapshot?.resumeReview) return;
      const target = e.target as HTMLElement | null;
      const typing = !!target && (target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName));
      const key = keyOf(e);
      const shortcut = findShortcut(key);
      if (!shortcut) return;
      if (typing && !(shortcut.whileTyping && key.startsWith("Ctrl+"))) return;
      const s = usePlayer.getState().snapshot;
      const settings = useSettings.getState().settings;
      const action = shortcut.command({
        seekStep: settings?.playback.seek_step_seconds ?? 10,
        volume: s?.volume ?? 100,
        muted: s?.muted ?? false,
        speed: s?.speed ?? 1,
        fullscreen: s?.fullscreen ?? false,
      });
      if (action === "open") {
        e.preventDefault();
        void openFileDialog();
        return;
      }
      if (action === "search") {
        e.preventDefault();
        const box = document.getElementById(SEARCH_BOX_ID);
        box?.focus();
        if (box instanceof HTMLInputElement) box.select();
        else box?.click();
        return;
      }
      if (!isActive(s) || action === null) return;
      e.preventDefault();
      if (action === "screenshot") void takeScreenshot();
      else if (action === "fullscreen") void toggleFullscreen();
      else if (action === "next") void usePlayer.getState().queueCommand({ type: "next" });
      else if (action === "previous") void usePlayer.getState().previous();
      else void usePlayer.getState().send(action);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
}
