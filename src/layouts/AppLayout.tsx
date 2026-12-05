import { useEffect } from "react";
import { Outlet } from "react-router";
import { Sidebar } from "@/components/Sidebar";
import { NowPlayingBar } from "@/components/NowPlayingBar";
import { Toasts } from "@/components/Toasts";
import { usePlayer } from "@/stores/player";
import { useSettings } from "@/stores/settings";
import { useLibraries } from "@/stores/libraries";
import { usePlayerShortcuts } from "@/hooks/usePlayerShortcuts";
import { useScans } from "@/stores/scans";
import { useMetadata } from "@/stores/metadata";
import { initArt } from "@/services/backend";

export function AppLayout() {
  usePlayerShortcuts();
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
        <main className="min-w-0 flex-1 overflow-y-auto">
          <div className="mx-auto max-w-[1400px] px-10 pt-9 pb-12">
            <Outlet />
          </div>
        </main>
      </div>
      <NowPlayingBar />
      <Toasts />
    </div>
  );
}
