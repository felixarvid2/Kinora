import { useEffect, useRef, useState } from "react";
import { useNavigate } from "react-router";
import { Dialog } from "./Dialog";
import { Button } from "./ui";
import { t } from "@/i18n";
import { toast } from "@/stores/toasts";
import { backend, inTauri } from "@/services/backend";
import { deviceName, poll, receiveScreen, type Transfer } from "@/services/screenTransfer";
import { formatTime } from "@/lib/format";
import type { RemoteServer } from "@/types/api";

type Incoming = { account: RemoteServer; offer: Transfer; title: string };
function decline(account: RemoteServer, offer: Transfer) {
  void backend.screenExchange(account, { action: "cancel", id: offer.id }).catch(() => {});
}

// Stay mounted across Android's automatic switch to the full-screen player.
export function IncomingScreen({ active }: { active: boolean }) {
  const navigate = useNavigate();
  const [incoming, setIncoming] = useState<Incoming>();
  const [busy, setBusy] = useState(false);
  const controller = useRef<AbortController | null>(null);
  useEffect(() => () => controller.current?.abort(), []);
  useEffect(() => {
    if (!inTauri() || incoming || active) return;
    let stopped = false;
    let timer: ReturnType<typeof setTimeout>;
    const check = async () => {
      try {
        if (document.hidden || window.__KINORA_LOCKED__) return;
        const accounts = await backend.remoteServers();
        const results = await Promise.all(accounts.map(async account => {
          const offer = (await poll(account, true).catch(() => null))?.incoming;
          if (!offer || offer.phase !== "offered" || stopped) return;
          try {
            const { screenTitle } = await import("@/services/screenSource");
            return { account, offer, title: await screenTitle(account, offer.media) };
          } catch { decline(account, offer); }
        }));
        if (stopped || document.hidden || window.__KINORA_LOCKED__) return;
        const first = results.find(Boolean);
        if (first) setIncoming(first);
      } catch { /* Offline devices do not advertise. */ }
      finally { if (!stopped) timer = setTimeout(check, 5000); }
    };
    void check();
    return () => { stopped = true; clearTimeout(timer); };
  }, [incoming, active]);

  useEffect(() => {
    if (!incoming) return;
    const { account, offer } = incoming;
    if (active && !busy) {
      decline(account, offer);
      setIncoming(undefined);
      return;
    }
    let stopped = false;
    const timer = setInterval(async () => {
      const current = await backend.screenExchange(account, { action: "status", id: offer.id }).catch(() => null);
      if (stopped) return;
      if (busy) {
        if (current && "phase" in current && current.phase === "cancelled") controller.current?.abort();
      } else if (!current || !("phase" in current) || current.phase !== "offered") setIncoming(undefined);
    }, 2500);
    return () => { stopped = true; clearInterval(timer); };
  }, [incoming, busy, active]);

  if (!incoming) return null;
  const { account, offer, title } = incoming;
  const close = () => {
    controller.current?.abort();
    decline(account, offer);
    if (!controller.current) setIncoming(undefined);
  };
  const accept = async () => {
    if (controller.current) return;
    const job = new AbortController();
    controller.current = job;
    setBusy(true);
    try {
      const { openScreen } = await import("@/services/screenSource");
      await receiveScreen(account, offer, job.signal, (location, media, signal) => openScreen(account, title, location, media, signal));
      navigate("/player", { replace: true });
    } catch (e) {
      if (!job.signal.aborted) {
        const reason = (e as Error).message;
        toast.error(reason === "language" ? t("The selected tracks are unavailable here.")
          : reason === "edition" ? t("This version differs from the original.")
          : t("Could not continue here. Check the source and connection."));
      }
    } finally { controller.current = null; setBusy(false); setIncoming(undefined); }
  };
  return <Dialog open title={t("Continue on this screen?")} onClose={close}>
    <p className="text-sm text-muted">{deviceName(offer.device)} · {account.name} · {account.username}</p>
    <p className="my-3 break-words">{title} · {formatTime(offer.media.positionMs / 1000)}</p>
    {busy && <p role="status" className="mb-3">{t("Preparing playback on this device…")}</p>}
    <div className="flex flex-wrap gap-3">
      {!busy && <Button onClick={() => void accept()}>{t("Continue here")}</Button>}
      <Button onClick={close}>{busy ? t("Cancel") : t("Decline")}</Button>
    </div>
  </Dialog>;
}
