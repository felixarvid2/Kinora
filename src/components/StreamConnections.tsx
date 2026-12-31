import { useEffect, useRef, useState } from "react";
import { useLocation, useNavigate } from "react-router";
import { ArrowLeft, ChevronRight, Cloud, ExternalLink, Film, LoaderCircle, Play, Puzzle, RefreshCw, type LucideIcon } from "lucide-react";
import { useDebridConnection } from "@/hooks/useDebridConnection";
import { useLoad } from "@/hooks/useLoad";
import { t } from "@/i18n";
import { formatBytes } from "@/lib/items";
import { backend, inTauri } from "@/services/backend";
import { debridError, debridStatus, playCloudFile } from "@/services/debrid";
import { usePlayer } from "@/stores/player";
import { StremioAddons } from "./StremioAddons";
import { RDPlusSettings } from "./RDPlus";
import type { DebridTorrent } from "@/types/api";
import { Dialog } from "./Dialog";
import { Button, IconButton, TextInput } from "./ui";

export function ServiceRow({ icon: Icon, title, description, onClick }: {
  icon: LucideIcon; title: string; description: string; onClick: () => void;
}) {
  return (
    <button type="button" aria-label={title} aria-haspopup="dialog" onClick={onClick}
      className="flex w-full items-center gap-3 rounded-lg px-1 py-4 text-left hover:bg-surface-2">
      <Icon className="shrink-0 text-accent" size={20} aria-hidden />
      <span className="min-w-0 flex-1">
        <span className="block text-sm font-medium">{title}</span>
        <span className="mt-1 block text-xs leading-relaxed text-muted">{description}</span>
      </span>
      <ChevronRight className="shrink-0 text-faint" size={18} aria-hidden />
    </button>
  );
}

export function StreamConnections() {
  const route = useLocation();
  const [open, setOpen] = useState(route.state?.debrid === true);
  const [addonsOpen, setAddonsOpen] = useState(false);
  const fromAddons = useRef(false);
  const { connection, setConnection, error, setError } = useDebridConnection();
  const [busy, setBusy] = useState(false);

  const change = async (form?: HTMLFormElement) => {
    const field = form?.elements.namedItem("token");
    const key = field instanceof HTMLInputElement ? field.value.trim() : "";
    if (field instanceof HTMLInputElement) field.value = "";
    if (form && !key) { setError(debridError(new Error("rd_auth"))); return; }
    setBusy(true);
    setError("");
    try {
      if (form) await backend.debridConnect(key);
      else await backend.debridDisconnect();
      setConnection(form ? { provider: "off" } : null);
      if (form && fromAddons.current) {
        fromAddons.current = false;
        setOpen(false);
        setAddonsOpen(true);
      }
    } catch (e) {
      setError(debridError(e));
    } finally { setBusy(false); }
  };

  return (
    <>
      <ServiceRow icon={Cloud} title="Real-Debrid" onClick={() => setOpen(true)}
        description={connection === undefined ? t("Loading…") : connection
          ? t("Connected · My torrents and RD+ settings") : t("Connect your account to browse your torrents.")} />
      <ServiceRow icon={Puzzle} title={t("Stremio add-ons")} onClick={() => setAddonsOpen(true)}
        description={t("Manage Torrentio and other stream add-ons.")} />
      <Dialog open={addonsOpen} title={t("Stremio add-ons")} onClose={() => setAddonsOpen(false)}>
        <StremioAddons connected={connection === undefined ? undefined : !!connection}
          connect={() => { fromAddons.current = true; setAddonsOpen(false); setOpen(true); }} />
      </Dialog>
      <Dialog open={open} title="Real-Debrid" onClose={() => { fromAddons.current = false; setOpen(false); }}>
        {error && <p role="alert" className="mb-3 text-sm text-danger">{error}</p>}
        {connection === undefined ? <p>{t("Loading…")}</p> : connection ? (
          <div className="space-y-4">
            <RDPlusSettings provider={connection.provider} busy={busy} setBusy={setBusy}
              onChange={(provider) => setConnection({ provider })} />
            <CloudLibrary busy={busy} disconnect={() => void change()} />
          </div>
        ) : !inTauri() ? (
          <p>{t("Open the Kinora app to connect Real-Debrid.")}</p>
        ) : (
          <form className="space-y-4" onSubmit={(e) => { e.preventDefault(); void change(e.currentTarget); }}>
            <p className="text-sm leading-relaxed text-muted">{t("Stream videos from your Real-Debrid torrents. Your personal API token is saved in this device’s keychain.")}</p>
            <label className="block text-sm font-medium">
              {t("Real-Debrid API token")}
              <TextInput className="mt-2 h-11 w-full" type="password" name="token" required
                autoComplete="off" autoCapitalize="none" spellCheck={false} maxLength={1024} disabled={busy} />
            </label>
            <button type="button" className="flex items-center gap-2 text-sm text-accent"
              onClick={() => void backend.debridTokenPage().catch((e) => setError(debridError(e)))}>
              <ExternalLink size={15} />{t("Get my API token")}
            </button>
            <p className="text-xs leading-relaxed text-muted">{t("Play via Real-Debrid adds the magnet to your account. With autoplay on, the next episode is also added.")}</p>
            <Button className="w-full" variant="primary" type="submit" disabled={busy} icon={busy ? LoaderCircle : Cloud}>
              {busy ? t("Connecting…") : t("Connect")}
            </Button>
          </form>
        )}
      </Dialog>
    </>
  );
}

function CloudLibrary({ busy, disconnect }: { busy: boolean; disconnect: () => void }) {
  const [page, setPage] = useState(1);
  const [item, setItem] = useState<DebridTorrent | null>(null);
  const list = useLoad(() => backend.debridTorrents(page), [page]);
  return (
    <div className="space-y-4">
      {item ? <CloudFiles item={item} back={() => setItem(null)} /> : (
        <>
          <div className="flex items-center justify-between">
            <h3 className="font-semibold">{t("My torrents")}</h3>
            <IconButton icon={RefreshCw} label={t("Refresh torrents")} onClick={() => void list.reload()} />
          </div>
          {list.error ? <p role="alert" className="text-sm text-danger">{debridError(list.error)}</p>
            : !list.data ? <p>{t("Loading…")}</p>
            : !list.data.length ? <p className="text-sm text-muted">{t("No torrents on this page. Choose Play via Real-Debrid on a magnet source.")}</p>
            : <ul className="divide-y divide-line">
              {list.data.map((torrent) => (
                <li key={torrent.id}>
                  <button type="button" className="flex w-full items-center gap-3 rounded-lg px-1 py-3 text-left hover:bg-surface-2" onClick={() => setItem(torrent)}>
                    <Film className="shrink-0 text-accent" size={19} />
                    <span className="min-w-0 flex-1">
                      <span className="block truncate text-sm font-semibold">{torrent.filename}</span>
                      <span className="text-xs text-muted">{debridStatus(torrent.status, torrent.progress)}</span>
                    </span>
                    <ChevronRight className="shrink-0 text-muted" size={16} />
                  </button>
                </li>
              ))}
            </ul>}
          {(page > 1 || list.data?.length === 50) && (
            <div className="flex justify-between">
              <Button disabled={page === 1} onClick={() => setPage(page - 1)}>{t("Previous page")}</Button>
              <Button disabled={list.data?.length !== 50} onClick={() => setPage(page + 1)}>{t("Next page")}</Button>
            </div>
          )}
        </>
      )}
      <div className="border-t border-line pt-3">
        <Button variant="ghost" disabled={busy} onClick={disconnect}>{t("Disconnect Real-Debrid")}</Button>
      </div>
    </div>
  );
}

function CloudFiles({ item, back }: { item: DebridTorrent; back: () => void }) {
  const navigate = useNavigate();
  const { data, error, reload } = useLoad(() => backend.debridInfo(item.id), [item.id]);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState("");
  const opening = useRef<AbortController | null>(null);
  useEffect(() => () => opening.current?.abort(), []);
  const choosing = data?.status === "waiting_files_selection";
  const ready = data?.status === "downloaded";
  const files = data?.files.filter((f) => (choosing || f.selected === 1)
    && /\.(mkv|mp4|mov|m4v|webm|avi|mpg|mpeg|ts|ogv|m2ts|wmv)$/i.test(f.path));
  useEffect(() => {
    if (!data || error || !["magnet_conversion", "queued", "downloading", "compressing", "uploading"].includes(data.status)) return;
    const timer = setTimeout(() => void reload(), 5000);
    return () => clearTimeout(timer);
  }, [data, error, reload]);

  const choose = async (fileId: number, title: string) => {
    setBusy(true);
    setFailure("");
    try {
      if (choosing) {
        await backend.debridSelect(item.id, fileId);
        await reload();
      } else {
        const request = new AbortController();
        opening.current = request;
        await playCloudFile(item.id, fileId, title, request.signal);
        await usePlayer.getState().refresh();
        if (!request.signal.aborted) navigate("/player");
      }
    } catch (e) { setFailure(debridError(e)); }
    finally { setBusy(false); }
  };

  return (
    <>
      <div className="flex items-center justify-between">
        <Button icon={ArrowLeft} variant="ghost" disabled={busy} onClick={back}>{t("My torrents")}</Button>
        <IconButton icon={RefreshCw} label={t("Refresh files")} onClick={() => void reload()} />
      </div>
      <p className="text-sm font-semibold break-all">{item.filename}</p>
      {(error || failure) && <p role="alert" className="text-sm text-danger">{failure || debridError(error)}</p>}
      {!data && !error && <p>{t("Loading…")}</p>}
      {data && <p className="text-sm text-muted">{debridStatus(data.status, data.progress)}</p>}
      {choosing && <p className="text-xs text-muted">{t("Select one video to download to Real-Debrid.")}</p>}
      {(choosing || ready) && files?.length === 0 && <p>{t("No video files found.")}</p>}
      {(choosing || ready) && files?.map((file) => {
        const name = file.path.split("/").pop() || item.filename;
        return (
          <button type="button" key={file.id} disabled={busy} onClick={() => void choose(file.id, name)}
            className="flex w-full items-center gap-3 rounded-xl bg-surface-2 p-3 text-left hover:bg-surface-3 disabled:opacity-50">
            {choosing ? <Cloud size={18} className="shrink-0 text-accent" /> : <Play size={18} className="shrink-0 text-accent" />}
            <span className="min-w-0">
              <span className="block text-sm break-all">{name}</span>
              <span className="text-xs text-muted">{choosing ? t("Select a file") : t("Play")} · {formatBytes(file.bytes)}</span>
            </span>
          </button>
        );
      })}
    </>
  );
}
