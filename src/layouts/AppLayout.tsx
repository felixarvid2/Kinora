import { useEffect } from "react";
import { Outlet, useLocation } from "react-router";
import { Sidebar } from "@/components/Sidebar";
import { NowPlayingBar } from "@/components/NowPlayingBar";
import { Toasts } from "@/components/Toasts";
import { usePlayer } from "@/stores/player";
import { useSettings } from "@/stores/settings";
import { useLibraries } from "@/stores/libraries";
import { usePlayerShortcuts } from "@/hooks/usePlayerShortcuts";
import { pageKey, useRouteFocus } from "@/hooks/useRouteFocus";
import { useScans } from "@/stores/scans";
import { useMetadata } from "@/stores/metadata";
import { initArt } from "@/services/backend";

export function AppLayout() {
  usePlayerShortcuts();
  const pageName = useRouteFocus();
  const { pathname } = useLocation();
  useEffect(() => {
    const disconnects: (() => void)[] = [];
    let cancelled = false;
    const keep = (off: () => void) => (cancelled ? off() : disconnects.push(off));
    void initArt().catch(() => undefined);
    void useSettings.getState().load();
    void useLibraries.getState().refresh();
    void usePlayer.getState().connect().then(keep);
    void useScans
      .getState()
      .connect()
      .then(keep);
    void useMetadata.getState().connect().then(keep);
    return () => {
      cancelled = true;
      disconnects.forEach((off) => off());
    };
  }, []);

  return (
    <div className="flex h-full flex-col">
      <div className="flex min-h-0 flex-1">
        <Sidebar />
        <main key={pageKey(pathname)} className="min-w-0 flex-1 overflow-y-auto">
          <div className="mx-auto max-w-[1400px] px-10 pt-9 pb-12">
            <Outlet />
          </div>
        </main>
      </div>
      <NowPlayingBar />
      <Toasts />
      {/* A new element for each page: WebKitGTK reports an added element in a
          live region to screen readers, but not changed text. */}
      <div role="status" aria-live="polite" className="sr-only">
        {pageName && <p key={pageName}>{pageName}</p>}
      </div>
    </div>
  );
}
