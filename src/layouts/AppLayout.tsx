import { useEffect } from "react";
import { Outlet } from "react-router";
import { Sidebar } from "@/components/Sidebar";
import { NowPlayingBar } from "@/components/NowPlayingBar";
import { Toasts } from "@/components/Toasts";
import { usePlayer } from "@/stores/player";
import { useSettings } from "@/stores/settings";
import { useLibraries } from "@/stores/libraries";
import { usePlayerShortcuts } from "@/hooks/usePlayerShortcuts";

export function AppLayout() {
  usePlayerShortcuts();
  useEffect(() => {
    let disconnect: (() => void) | undefined;
    let cancelled = false;
    void useSettings.getState().load();
    void useLibraries.getState().refresh();
    void usePlayer
      .getState()
      .connect()
      .then((off) => (cancelled ? off() : (disconnect = off)));
    return () => {
      cancelled = true;
      disconnect?.();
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
