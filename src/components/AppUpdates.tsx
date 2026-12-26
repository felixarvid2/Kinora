import { useEffect } from "react";
import { useLocation } from "react-router";
import { create } from "zustand";
import { Download, RefreshCw, X } from "lucide-react";
import { t } from "@/i18n";
import { isAndroid } from "@/lib/device";
import { backend, type UpdateResult } from "@/services/backend";
import { toast } from "@/stores/toasts";
import { isActive, usePlayer } from "@/stores/player";
import { Button, IconButton, Toggle } from "./ui";

const AUTO = "kinora.autoUpdates";

interface Updates {
  automatic: boolean;
  status: UpdateResult["status"] | "idle" | "error";
  version?: string;
  path?: string;
  busy: boolean;
  dismissed?: string;
}

function automaticEnabled() {
  try {
    return localStorage.getItem(AUTO) !== "off";
  } catch {
    return false;
  }
}

export const useUpdates = create<Updates>(() => ({
  automatic: automaticEnabled(),
  status: "idle",
  busy: false,
}));

async function update(action: "auto" | "check" | "install") {
  const { busy, automatic, version } = useUpdates.getState();
  if (busy || (action === "auto" && !automatic)) return;
  useUpdates.setState({ busy: true });
  try {
    const result = await backend.appUpdate(action, action === "install" ? version : undefined);
    if (result.status === "opened") {
      // The installer can be cancelled. Keep the download available in About.
      useUpdates.setState({ dismissed: version, status: "ready" });
    } else if (result.status === "manual") {
      useUpdates.setState({ status: "manual", path: result.path });
    } else if (result.status === "permission") {
      useUpdates.setState({ status: "permission" });
    } else {
      useUpdates.setState({
        status: result.status,
        version: result.status === "ready" ? result.version : undefined,
        path: result.status === "ready" ? result.path : undefined,
      });
    }
  } catch {
    // Network failures never interrupt playback or bring up a startup dialog.
    if (action === "install") toast.error(t("Could not start installation. Check for updates again in Settings → About."));
    useUpdates.setState({ status: "error", version: undefined, path: undefined });
  } finally {
    useUpdates.setState({ busy: false });
  }
}

function Install({ version, settings = false }: { version: string; settings?: boolean }) {
  const { status, busy, path } = useUpdates();
  return (
    <>
      <div className="min-w-0 flex-1 text-sm" role="status">
        <p className="font-semibold">{t("Kinora {version} is ready to install", { version })}</p>
        <p className="text-xs text-muted">
          {status === "permission"
            ? t("Allow Kinora to install apps in Android settings, then tap Install again.")
            : status === "manual" ? t("Open the downloaded .deb with your package installer.")
            : isAndroid() ? t("Downloaded from GitHub and verified. Android will ask you to confirm.")
            : t("Checksum verified. Confirm the update in your package installer, then restart Kinora.")}
        </p>
        {path && (settings || status === "manual") && (
          <code dir="ltr" className="mt-1 block text-xs break-all select-text">{path}</code>
        )}
      </div>
      <Button variant="primary" icon={Download} disabled={busy} onClick={() => void update("install")}>{t("Install")}</Button>
    </>
  );
}

/** The native checker remembers successful checks across launches. */
export function UpdateNotice() {
  const { automatic, version, dismissed } = useUpdates();
  const playing = usePlayer((p) => isActive(p.snapshot) && p.snapshot.hasVideo);
  const { pathname } = useLocation();
  useEffect(() => {
    if (!automatic) return;
    const check = () => {
      if (!document.hidden && useUpdates.getState().status !== "permission") void update("auto");
    };
    check();
    const timer = setInterval(check, 6 * 60 * 60 * 1000);
    document.addEventListener("visibilitychange", check);
    window.addEventListener("online", check);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", check);
      window.removeEventListener("online", check);
    };
  }, [automatic]);
  if (!automatic || !version || version === dismissed || playing || pathname === "/player" || pathname === "/settings/about") return null;
  return (
    <aside className="flex shrink-0 items-center gap-2 border-t border-line bg-surface px-4 py-3 phone:pr-2">
      <Install version={version} />
      <IconButton icon={X} label={t("Remind me later")} onClick={() => useUpdates.setState({ dismissed: version })} />
    </aside>
  );
}

export function UpdateSettings() {
  const { automatic, status, busy, version } = useUpdates();
  return (
    <div className="my-4 border-y border-line pb-4">
      <Toggle label={t("Download app updates automatically")}
        description={isAndroid()
          ? t("Check GitHub every six hours while Kinora is open. Downloads can use mobile data. You choose when to install.")
          : t("Check GitHub every six hours while Kinora is open and download the latest .deb. You choose when to install.")}
        checked={automatic}
        onChange={(on) => {
          try {
            localStorage.setItem(AUTO, on ? "on" : "off");
          } catch {
            toast.error(t("Could not save your update preference."));
          }
          useUpdates.setState({ automatic: on });
        }}
      />
      {version && <div className="mb-3 flex items-center gap-3"><Install version={version} settings /></div>}
      <div className="flex flex-wrap items-center gap-2">
        <Button icon={RefreshCw} disabled={busy} onClick={() => void update("check")}>{t("Check for updates")}</Button>
        <span className="text-sm text-muted" role="status">
          {busy ? t("Preparing update…")
            : status === "current" ? t("Kinora is up to date.")
            : status === "unofficial" ? t("Updates require an official Kinora installation.")
            : status === "error" ? t("Update failed. Check your connection and free space, then try again.")
            : null}
        </span>
      </div>
    </div>
  );
}
