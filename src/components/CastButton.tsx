import { useState } from "react";
import { Cast, RefreshCw, Tv } from "lucide-react";
import { backend } from "@/services/backend";
import { usePlayer } from "@/stores/player";
import { trackLabel } from "@/lib/format";
import { t } from "@/i18n";
import type { PlaybackSnapshot } from "@/types/api";
import { Dialog } from "./Dialog";
import { Button, IconButton, TextInput } from "./ui";

type Device = { name: string; address: string };

export function CastButton({ s }: { s: PlaybackSnapshot }) {
  const [open, setOpen] = useState(false);
  const [devices, setDevices] = useState<Device[]>([]);
  const [address, setAddress] = useState("");
  const [searching, setSearching] = useState(false);
  const [connecting, setConnecting] = useState(false);
  const [error, setError] = useState("");
  const track = s.tracks.find((v) => v.kind === "subtitle" && v.id === s.subtitleTrack);

  async function search() {
    setSearching(true);
    setError("");
    try {
      setDevices(await backend.castDevices());
    } catch (e) {
      setError((e as Error).message);
    } finally {
      setSearching(false);
    }
  }

  async function start(device: Device) {
    if (!s.location || connecting) return;
    setConnecting(true);
    setError("");
    try {
      await backend.castStart(device, s.location);
      setOpen(false);
    } catch (e) {
      setError((e as Error).message);
    } finally {
      setConnecting(false);
    }
  }

  function close() {
    if (connecting) void usePlayer.getState().send({ type: "stop" });
    setOpen(false);
  }

  return (
    <>
      <IconButton icon={Cast} label={t("Cast to Chromecast")} className="size-11 text-current" size={22} onClick={() => {
        setOpen(true);
        if (!searching) void search();
      }} />
      <Dialog open={open} title={t("Cast to Chromecast")} onClose={close}>
        <p className="mb-3 text-sm text-muted">{t("Keep Kinora open on the same Wi-Fi as your Chromecast.")}</p>
        <p className="mb-4 text-sm">{track ? t("Subtitles on TV · {track}", { track: trackLabel(track) })
          : t("No subtitles selected. Choose a track in the player before casting.")}</p>
        {connecting ? <p role="status">{t("Connecting to Chromecast…")}</p> : (
          <>
            <div className="flex items-center justify-between gap-2">
              <p role="status" className="text-sm text-muted">
                {searching ? t("Looking for devices…") : devices.length ? t("Choose a device") : t("No Chromecast found. Try its IP address.")}
              </p>
              <IconButton icon={RefreshCw} label={t("Search again")} disabled={searching} onClick={() => void search()} />
            </div>
            {devices.map((device) => (
              <button type="button" className="mt-2 flex w-full items-center gap-3 rounded-xl bg-surface-2 p-3 text-left hover:bg-surface-3"
                key={device.address} onClick={() => void start(device)}>
                <Tv size={20} className="text-accent" />
                <span className="flex-1 truncate">{device.name}</span>
                <span className="text-xs text-muted">{device.address}</span>
              </button>
            ))}
            <form className="mt-5 flex gap-2 border-t border-line pt-4" onSubmit={(event) => {
              event.preventDefault();
              void start({ name: address.trim(), address: address.trim() });
            }}>
              <TextInput className="pointer-events-auto min-w-0 flex-1" aria-label={t("Chromecast IP address")} placeholder="192.168.1.25"
                value={address} onChange={(e) => setAddress(e.target.value)} />
              <Button type="submit" variant="primary" icon={Cast} disabled={!address.trim()}>{t("Start casting")}</Button>
            </form>
            {error && <p role="alert" className="mt-3 text-sm text-danger">{error}</p>}
          </>
        )}
      </Dialog>
    </>
  );
}
