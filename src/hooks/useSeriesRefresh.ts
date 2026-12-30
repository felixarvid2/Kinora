import { useEffect, useRef } from "react";
import { backend, on } from "@/services/backend";
import { cancelRefreshes, checkAirDates, refreshLibraryEpisode, refreshShows, syncWatched, useFollows } from "@/services/followedShows";
import { useScans } from "@/stores/scans";
import { useSettings } from "@/stores/settings";
import { useProfileRevision } from "@/services/profileQueue";
import { useOnline } from "./useOnline";

/** No network work for someone who has never followed a show. Keep
 * cached dates useful offline and recheck when Kinora becomes visible. */
export function useSeriesRefresh() {
  const active = useFollows(s => s.shows.length > 0);
  const online = useOnline();
  const lookup = useSettings(s => s.settings?.metadata.online_lookup);
  const revision = useScans(s => s.revision);
  const profile = useProfileRevision(s => s.value);
  const previous = useRef(revision);
  useEffect(() => {
    if (!active || lookup == null) return;
    const run = () => {
      if (document.visibilityState === "hidden") return;
      const scan = previous.current !== revision;
      previous.current = revision;
      checkAirDates();
      void refreshShows(scan ? "scan" : "auto", online, lookup);
    };
    run();
    const onVisible = () => run();
    const timer = setInterval(onVisible, 60000);
    document.addEventListener("visibilitychange", onVisible);
    window.addEventListener("focus", onVisible);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", onVisible);
      window.removeEventListener("focus", onVisible);
      cancelRefreshes();
    };
  }, [active, online, lookup, revision]);
  useEffect(() => {
    if (!active) return;
    void syncWatched();
    const off = on<string>("player://stream-progress", location => void syncWatched(location));
    return () => { void off.then(stop => stop()); };
  }, [active, profile, revision]);
  useEffect(() => {
    if (!active) return;
    const off = on<{ itemId?: number; remote?: string }>("player://library-progress", ({ itemId, remote: location }) => {
      if (itemId != null) {
        void refreshLibraryEpisode(itemId);
        return;
      }
      const remote = location && /^(https?:\/\/[^/]+)\/api\/items\/(\d+)\/stream$/.exec(location);
      if (remote) {
        if (online && lookup) void backend.remoteServers().then(servers => {
          const server = servers.find(s => s.url === remote[1]);
          if (server) return refreshLibraryEpisode(Number(remote[2]), "episode", null, server.id);
        }).catch(() => undefined);
        return;
      }
    });
    return () => { void off.then(stop => stop()); };
  }, [active, online, lookup]);
}
