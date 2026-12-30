import { useCallback, useEffect, useState } from "react";
import { ArrowUp, File, Folder, ShieldCheck } from "lucide-react";
import { backend } from "@/services/backend";
import { useBack } from "@/lib/back";
import { useDevicePicker, type PickRequest } from "@/stores/devicePicker";
import type { DeviceFolder } from "@/types/api";
import { t } from "@/i18n";
import { Dialog } from "./Dialog";
import { Button, IconButton, TextInput } from "./ui";

/** The file picker of the Android app, shown when something asks for a path. */
export function DevicePicker() {
  const request = useDevicePicker((s) => s.request);
  const answer = useDevicePicker((s) => s.answer);
  return (
    <Dialog open={!!request} title={request?.title ?? ""} onClose={() => answer(null)}>
      {request && <Picker request={request} onPick={answer} />}
    </Dialog>
  );
}

/** Where the picker was last, so that the next file is a tap away. */
let lastFolder: string | undefined;

function Picker({ request, onPick }: { request: PickRequest; onPick: (path: string) => void }) {
  const [allowed, setAllowed] = useState<boolean | null>(null);
  const [folder, setFolder] = useState<DeviceFolder | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [name, setName] = useState(request.name ?? "");

  const go = useCallback(async (path?: string) => {
    try {
      const next = await backend.browseDevice(path);
      setFolder(next);
      setError(null);
      lastFolder = next.path ?? undefined;
    } catch (e) {
      setError((e as Error).message);
    }
  }, []);

  const check = useCallback(async () => {
    try {
      setAllowed(await backend.storageAccess());
    } catch (e) {
      setError((e as Error).message);
    }
  }, []);
  // The answer is given on a page of Android's settings: look again after it.
  useEffect(() => {
    void check();
    const back = () => document.visibilityState === "visible" && void check();
    document.addEventListener("visibilitychange", back);
    window.addEventListener("focus", back);
    return () => {
      document.removeEventListener("visibilitychange", back);
      window.removeEventListener("focus", back);
    };
  }, [check]);
  useEffect(() => {
    if (!allowed) return;
    const start = lastFolder;
    void backend
      .browseDevice(start)
      .then(setFolder)
      // The folder is gone, or its memory card is.
      .catch(() => go());
  }, [allowed, go]);

  const canGoUp = !!folder && !folder.top;
  const up = () => void go(folder?.parent ?? undefined);
  useBack(canGoUp, up);

  if (allowed === null && !error) return <p className="text-sm text-muted">{t("Loading…")}</p>;
  if (allowed === false) {
    return (
      <div className="flex flex-col items-start gap-4 text-sm leading-relaxed">
        <p>{t("Kinora needs access to the files on this device to play and organise them. Android asks you on the next page.")}</p>
        <p className="text-muted">{t("Your files stay on the device.")}</p>
        <Button variant="primary" icon={ShieldCheck} onClick={() => void backend.askForStorageAccess().catch((e: Error) => setError(e.message))}>
          {t("Allow access")}
        </Button>
        {error && <p role="alert" className="text-danger">{error}</p>}
      </div>
    );
  }

  const fits = (file: string) => !request.extensions || request.extensions.includes(file.split(".").pop()!.toLowerCase());
  const shown = folder?.entries.filter((e) => e.isDir || (request.mode !== "folder" && fits(e.name))) ?? [];
  const exists = shown.some((e) => !e.isDir && e.name.toLowerCase() === name.trim().toLowerCase());
  const conflict = request.newFileOnly && folder?.entries.some((e) => e.name.toLowerCase() === name.trim().toLowerCase());
  const invalidType = request.newFileOnly && !!request.extensions?.length && !!name.trim()
    && !request.extensions.some(ext => name.trim().toLowerCase().endsWith("." + ext));
  const save = () => {
    if (exists && !window.confirm(t("Replace {name}?", { name: name.trim() }))) return;
    onPick(`${folder!.path}/${name.trim()}`);
  };
  return (
    <div className="flex flex-col gap-3">
      <div className="flex items-center gap-2">
        <IconButton icon={ArrowUp} label={t("Up one folder")} disabled={!canGoUp} onClick={up} />
        <h3 className="min-w-0 flex-1 truncate text-sm font-semibold">{folder?.path ? folder.name : t("Storage")}</h3>
        {request.mode === "folder" && (
          <Button variant="primary" disabled={!folder?.path} onClick={() => onPick(folder!.path!)}>{t("Choose this folder")}</Button>
        )}
      </div>
      {error && <p role="alert" className="text-sm text-danger">{error}</p>}
      {request.mode === "save" && (
        <div className="flex gap-2">
          <TextInput aria-label={t("File name")} value={name} onChange={(e) => setName(e.target.value)} className="min-w-0 flex-1" />
          <Button variant="primary" disabled={!folder?.path || !name.trim() || name.includes("/") || conflict || invalidType} onClick={save}>{t("Save")}</Button>
        </div>
      )}
      {conflict && <p role="alert" className="text-sm text-danger">{t("This name is taken. Choose a new file name.")}</p>}
      {invalidType && <p role="alert" className="text-sm text-danger">{t("Use a file name ending in {extension}.", { extension: "." + request.extensions?.[0] })}</p>}
      <ul className="-mx-2 flex min-h-48 flex-col">
        {shown.map((e) => (
          <li key={e.path}>
            <button
              type="button"
              disabled={!e.isDir && request.mode === "save"}
              onClick={() => (e.isDir ? void go(e.path) : onPick(e.path))}
              className="flex min-h-12 w-full items-center gap-3 rounded-lg px-2 text-left text-sm hover:bg-surface-2 disabled:text-faint"
            >
              {e.isDir ? <Folder size={18} className="shrink-0 text-accent" aria-hidden /> : <File size={18} className="shrink-0 text-faint" aria-hidden />}
              <span className="min-w-0 flex-1 py-2 break-words">{e.name}</span>
            </button>
          </li>
        ))}
        {folder && !shown.length && <li className="px-2 py-6 text-center text-sm text-muted">{t("Nothing to choose here")}</li>}
      </ul>
    </div>
  );
}
