import { IncomingScreen } from "@/components/IncomingScreen";
import { SyncConflicts } from "@/components/ScreenHandoff";
import { useTravelQueue } from "@/services/travel";
import { useCatalogueSync } from "@/services/catalogueSync";
import { lazy, Suspense, useEffect, useRef } from "react";
import { Outlet, useLocation, useNavigate } from "react-router";
import { Sidebar } from "@/components/Sidebar";
import { UpdateNotice } from "@/components/AppUpdates";
import { AndroidVideo } from "@/components/MiniPlayer";
import { BottomNav, TopBar } from "@/components/BottomNav";
import { DevicePicker } from "@/components/DevicePicker";
import { AudioChoiceDialog } from "@/components/AudioChoiceDialog";
import { ResumeDialog } from "@/components/ResumeDialog";
import { ServerRemote } from "@/components/ServerRemote";
import { Toasts } from "@/components/Toasts";
import { isActive, usePlayer } from "@/stores/player";
import { hasAppUpdates, isAndroid, isTv, usePhone } from "@/lib/device";
import { useSettings } from "@/stores/settings";
import { useLibraries } from "@/stores/libraries";
import { usePlayerShortcuts } from "@/hooks/usePlayerShortcuts";
import { pageKey, useRouteFocus } from "@/hooks/useRouteFocus";
import { useRemote } from "@/hooks/useRemote";
import { useSeriesRefresh } from "@/hooks/useSeriesRefresh";
import { useScans } from "@/stores/scans";
import { useMetadata } from "@/stores/metadata";
import { initArt, on, OPENED_EVENT } from "@/services/backend";
import { useDevicePicker } from "@/stores/devicePicker";

// Keep player controls and Cast setup out of the idle home screen, while
// the store and native video lifecycle stay connected across every route.
const TvServices = lazy(async () => ({ default: (await import("@/components/TvServices")).TvServices }));
const FocusPreview = lazy(async () => ({ default: (await import("@/components/TvPreview")).TvFocusPreview }));
const NowPlayingBar = lazy(async () => ({ default: (await import("@/components/NowPlayingBar")).NowPlayingBar }));
const CastFailure = lazy(async () => ({ default: (await import("@/components/CastButton")).CastFailure }));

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
  useSeriesRefresh();
  useCatalogueSync();
  useTravelQueue();
  const phone = usePhone() && !isTv();
  const previews = useSettings(s => isTv() && s.settings?.interface.tv_previews);
  const page = useRef<HTMLDivElement>(null);
  const watching = useFilmOnScreen();
  const active = usePlayer((p) => isActive(p.snapshot));
  const castFailed = usePlayer((p) => !!p.castError);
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
        {active && pathname !== "/player" && <Suspense fallback={null}><NowPlayingBar /></Suspense>}
        {phone && !watching && <BottomNav />}
      </div>
      {isAndroid() && <AndroidVideo page={page} fullscreen={pathname === "/player"} />}
      {isTv() && <Suspense fallback={null}><TvServices /></Suspense>}
      {previews && !watching && <Suspense fallback={null}><FocusPreview /></Suspense>}
      <DevicePicker />
      <Toasts />
      {castFailed && <Suspense fallback={null}><CastFailure /></Suspense>}
      <IncomingScreen active={active} />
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
