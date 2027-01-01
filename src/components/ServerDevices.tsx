import { useEffect, useRef, useState } from "react";
import { QRCodeSVG } from "qrcode.react";
import { screenLabels, screenLabel, saveScreenLabel, deviceName } from "@/services/screenTransfer";
import { Button, Select, Toggle } from "./ui";
import { Dialog } from "./Dialog";
import { backend } from "@/services/backend";
import { chooseSync, chooseProfile, profileEnabled, enabledFor, syncNow, useSyncStatus } from "@/services/catalogueSync";
import { useLoad } from "@/hooks/useLoad";
import { toast } from "@/stores/toasts";
import { t } from "@/i18n";
import type { RemoteServer } from "@/types/api";

export function ServerDevices({ server, close }: { server: RemoteServer; close: () => void }) {
  const { id } = server;
  const { data, error, reload } = useLoad(() => backend.serverDevices(id), [id]);
  const [label, setLabel] = useState(() => screenLabel(server));
  const [code, setCode] = useState("");
  const [extra, setExtra] = useState(() => profileEnabled(server));
  const [sync, setSync] = useState(() => enabledFor(server));
  const [busy, setBusy] = useState(false);
  const mounted = useRef(false);
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);
  const invite = async () => {
    const reply = await backend.deviceInvite(id);
    if (mounted.current) setCode(reply.code);
    else await backend.cancelInvite(id);
  };
  useEffect(() => {
    if (!code) return;
    const timer = setTimeout(() => { setCode(""); void reload(); }, 120000);
    return () => { clearTimeout(timer); void backend.cancelInvite(id).catch(() => {}); };
  }, [code, id, reload]);
  const run = async (task: () => Promise<unknown>) => {
    setBusy(true);
    try { await task(); } catch (e) { toast.error((e as Error).message); }
    finally { setBusy(false); }
  };
  const synchronise = () => run(async () => {
    const result = await syncNow();
    if (result?.conflicts.length) {
      close();
      useSyncStatus.setState({ show: true });
    } else if (result) toast.success(t("Progress synced"));
  });
  return <Dialog open title={t("Devices and sync")} onClose={close}>
    <div className="space-y-4">
      <p className="break-all text-sm">{server.username} · {server.url}</p>
      <label className="flex flex-wrap items-center justify-between gap-2 text-sm">
        {t("This screen")}
        <Select label={t("This screen")} value={label}
          options={screenLabels.map(value => ({ value, label: deviceName(value) }))}
          onChange={value => { saveScreenLabel(server, value); setLabel(value); }} />
      </label>
      <Toggle label={t("Sync Streams progress")} checked={sync}
        description={t("Share the last 150 supported catalogue positions with this account only. Choose which position to keep when changes conflict. Playback links and credentials stay on this device.")}
        onChange={v => { chooseSync(server, v); setSync(v); if (!v) setExtra(false); if (v) void synchronise(); }} />
      {sync && <Toggle label={t("Sync queue, languages and subtitle preferences")}
        description={t("Share this profile’s queue, episode guides and track choices with this account. Requires Kinora Server 2.9.")}
        checked={extra} onChange={v => { chooseProfile(server, v); setExtra(v); if (v) void synchronise(); }} />}
      {sync && <Button disabled={busy} onClick={() => void synchronise()}>{t("Sync now")}</Button>}
      {error && <p role="alert" className="text-sm text-danger">{error.message}</p>}
      {data && (code ? <div className="space-y-3">
        <p className="text-sm text-muted">{t("Scan with your camera, then paste the code under Add a Kinora server on the other device. Valid once for two minutes. Keep this window open.")}</p>
        <QRCodeSVG value={code} size={180} marginSize={4} className="mx-auto" />
        <p className="break-all text-center font-mono select-text">{code}</p>
        <Button onClick={() => setCode("")}>{t("Cancel")}</Button>
      </div> : <Button disabled={busy} onClick={() => void run(invite)}>{t("Pair a device")}</Button>)}
      {data?.map(([device, label, seen]) => <div key={device} className="flex items-center justify-between gap-2">
        <div className="min-w-0 text-sm"><p className="truncate">{label} #{device}</p><p className="text-xs text-muted">{new Date(seen*1000).toLocaleString()}</p></div>
        <Button disabled={busy} onClick={() => void run(async () => { await backend.revokeDevice(id,device); await reload(); })}>{t("Revoke")}</Button>
      </div>)}
    </div>
  </Dialog>;
}
