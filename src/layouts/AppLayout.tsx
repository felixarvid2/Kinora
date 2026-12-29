import { SyncConflicts } from "@/components/ScreenHandoff";
import { useCatalogueSync } from "@/services/catalogueSync";
import { useEffect, useRef } from "react";
import { Outlet, useLocation, useNavigate } from "react-router";
import { Sidebar } from "@/components/Sidebar";
import { UpdateNotice } from "@/components/AppUpdates";
import { AndroidVideo } from "@/components/MiniPlayer";
import { NowPlayingBar } from "@/components/NowPlayingBar";
import { BottomNav, TopBar } from "@/components/BottomNav";
import { DevicePicker } from "@/components/DevicePicker";
import { AudioChoiceDialog } from "@/components/AudioChoiceDialog";
import { ResumeDialog } from "@/components/ResumeDialog";
import { ServerRemote } from "@/components/ServerRemote";
import { CastFailure } from "@/components/CastButton";
import { Toasts } from "@/components/Toasts";
import { isActive, usePlayer } from "@/stores/player";
import { hasAppUpdates, isAndroid, usePhone } from "@/lib/device";
import { useSettings } from "@/stores/settings";
import { useLibraries } from "@/stores/libraries";
import { usePlayerShortcuts } from "@/hooks/usePlayerShortcuts";
import { pageKey, useRouteFocus } from "@/hooks/useRouteFocus";
import { useRemote } from "@/hooks/useRemote";
import { useScans } from "@/stores/scans";
import { useMetadata } from "@/stores/metadata";
import { initArt, on, OPENED_EVENT } from "@/services/backend";
import { useDevicePicker } from "@/stores/devicePicker";

/** On Android a film shows on the Now Playing page: go there when one starts. */
function useFilmOnScreen() {
  const film = usePlayer((p) => (isActive(p.snapshot) && p.snapshot.hasVideo ? p.snapshot.location : null));
  const navigate = useNavigate();
  const { pathname } = useLocation();
  const here = useRef(pathname);
  here.current = pathname;
  useEffect(() => {
    if (isAndroid() && film && here.current !== "/player") navigate("/player");
  }, [film, navigate]);
  // What another app opens is shown at once, music too.
  useEffect(() => {
    if (!isAndroid()) return;
    const off = on(OPENED_EVENT, () => {
      useDevicePicker.getState().answer(null);
      if (here.current !== "/player") navigate("/player");
    });
    return () => void off.then((stop) => stop());
  }, [navigate]);
  return isAndroid() && !!film && pathname === "/player";
}

export function AppLayout() {
  usePlayerShortcuts();
  useRemote();
  useCatalogueSync();
  const phone = usePhone();
  const page = useRef<HTMLDivElement>(null);
  const watching = useFilmOnScreen();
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
    <>
      <div ref={page} data-app-page className="flex h-full flex-col">
        {phone && !watching && <TopBar />}
        <div className="flex min-h-0 flex-1">
          {!phone && !watching && <Sidebar />}
          <main key={pageKey(pathname)} className="min-w-0 flex-1 overflow-y-auto">
            <div className="mx-auto max-w-[1400px] px-10 pt-9 pb-12 phone:px-4 phone:pt-5 phone:pb-8">
              <Outlet />
            </div>
          </main>
        </div>
        {hasAppUpdates() && <UpdateNotice />}
        <ServerRemote />
        <NowPlayingBar />
        {phone && !watching && <BottomNav />}
      </div>
      {isAndroid() && <AndroidVideo page={page} fullscreen={pathname === "/player"} />}
      <DevicePicker />
      <Toasts />
      <CastFailure />
      <SyncConflicts />
      <ResumeDialog />
      <AudioChoiceDialog />
      {/* A new element for each page: WebKitGTK reports an added element in a
          live region to screen readers, but not changed text. */}
      <div role="status" aria-live="polite" className="sr-only">
        {pageName && <p key={pageName}>{pageName}</p>}
      </div>
    </>
  );
}
