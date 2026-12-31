import { useEffect, useRef } from "react";
import { useNavigate } from "react-router";
import { t } from "@/i18n";
import { useOpenHistory } from "@/hooks/useOpenHistory";
import { backend, on, LIBRARY_CHANGED_EVENT } from "@/services/backend";
import { quickPlay } from "@/services/streamLibrary";
import { parseStreamLocation } from "@/services/streamResume";
import { useProfileRevision } from "@/services/profileQueue";
import { usePlayer } from "@/stores/player";
import { useSettings } from "@/stores/settings";
import { usePhoneSession } from "@/stores/phoneRemote";
import { toast } from "@/stores/toasts";

/** Launcher links and search work even on the full-screen player. Only the
 * native side knows the private key behind an opaque launcher intent. */
export function TvServices() {
  usePhoneSession();
  const navigate = useNavigate();
  const open = useOpenHistory();
  const enabled = useSettings(s => s.settings?.interface.tv_watch_next);
  const online = useSettings(s => s.settings?.metadata.online_lookup);
  const revision = useProfileRevision(s => s.value);
  const resolve = useRef(async () => {});
  const failed = useRef(false);
  resolve.current = async () => {
    try {
      const action = await backend.tvPendingWatch();
      if (!action) return;
      if (action.source === "unavailable" || !useSettings.getState().settings?.interface.tv_watch_next) {
        toast.info(t("This programme is no longer available in this profile."));
      } else if (action.source === "library") {
        if (action.file !== null) await backend.playVersion(action.id, action.file, true);
        else if (!await usePlayer.getState().playItem(action.id)) return;
        navigate("/player");
      } else if (action.position) {
        await open(action.location, action.title, action.position);
      } else {
        const key = parseStreamLocation(action.location);
        if (!key?.episode) return;
        const item = quickPlay({ location: action.location.replace(/\/\d+\/\d+$/, ""),
          episode: key.episode, title: action.title, year: null, poster: null });
        navigate("/streams", { state: { streamTitle: item } });
      }
    } catch (e) { toast.error((e as Error).message); }
  };

  useEffect(() => {
    const off = on<string>("device://voice-search", phrase => {
      const query = phrase.trim().slice(0, 180);
      if (!query) return toast.info(t("Voice search is unavailable on this TV. Use the search field instead."));
      navigate("/search?q=" + encodeURIComponent(query));
    });
    return () => { void off.then(stop => stop()); };
  }, [navigate]);

  useEffect(() => {
    if (enabled === undefined) return;
    let live = true;
    const take = () => { if (live) void resolve.current(); };
    const off = on("device://watch-next", take);
    // Subscribe before draining the launch intent to cover both cold and warm starts.
    void off.then(take);
    return () => { live = false; void off.then(stop => stop()); };
  }, [enabled]);

  useEffect(() => {
    if (enabled === undefined) return;
    let live = true;
    const sync = async () => {
      const ok = await backend.tvWatchNext().catch(() => false);
      if (!live) return;
      if (!ok && !failed.current) toast.error(t("The TV could not update Watch Next. Check the home screen settings on your TV."));
      failed.current = !ok;
    };
    void sync();
    const off = enabled && on(LIBRARY_CHANGED_EVENT, () => { if (live) void sync(); });
    return () => { live = false; if (off) void off.then(stop => stop()); };
  }, [enabled, online, revision]);
  return null;
}
