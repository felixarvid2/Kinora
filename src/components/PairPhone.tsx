import { useEffect, useRef, useState } from "react";
import { QRCodeSVG } from "qrcode.react";
import { Smartphone } from "lucide-react";
import { t } from "@/i18n";
import { backend } from "@/services/backend";
import { disconnectPhone, useConnectedPhone } from "@/stores/phoneRemote";
import { toast } from "@/stores/toasts";
import { Dialog } from "./Dialog";
import { Button, Field } from "./ui";

type Invitation = Awaited<ReturnType<typeof backend.tvInvitePhone>>;
type Status = Awaited<ReturnType<typeof backend.tvPhoneStatus>>;

export function PairPhone() {
  const phone = useConnectedPhone(s => s.id);
  const [invitation, setInvitation] = useState<Invitation>();
  const [status, setStatus] = useState<Status>();
  const [busy, setBusy] = useState(false);
  const pending = useRef<string | null>(null);
  const mounted = useRef(false);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      if (pending.current) void disconnectPhone(pending.current);
      pending.current = null;
    };
  }, []);

  const close = () => {
    const id = pending.current;
    pending.current = null;
    setBusy(false);
    setInvitation(undefined);
    setStatus(undefined);
    if (id) void disconnectPhone(id);
  };

  const start = async () => {
    setBusy(true);
    try {
      const offer = await backend.tvInvitePhone();
      if (!mounted.current) return void disconnectPhone(offer.id);
      pending.current = offer.id;
      setStatus({ state: "scanning", seconds: 120 });
      setInvitation(offer);
    } catch {
      if (mounted.current) toast.error(t("Connect the TV to a private Wi-Fi or Ethernet network to pair your phone."));
    } finally {
      if (mounted.current) setBusy(false);
    }
  };

  useEffect(() => {
    if (!invitation) return;
    let live = true;
    let timer: ReturnType<typeof setTimeout>;
    const poll = async () => {
      const next = await backend.tvPhoneStatus(invitation.id).catch(() => null);
      if (!live || pending.current !== invitation.id) return;
      if (!next || next.state === "closed") {
        close();
        toast.info(t("Pairing ended. Scan a new code to try again."));
      } else if (next.state !== "connected") {
        setStatus(next);
        timer = setTimeout(poll, 750);
      }
    };
    void poll();
    return () => { live = false; clearTimeout(timer); };
  }, [invitation]);

  const confirm = async (id: string, code: number) => {
    setBusy(true);
    const ok = await backend.tvConfirmPhone(id, code).catch(() => false);
    if (pending.current !== id) return;
    setBusy(false);
    if (ok) {
      pending.current = null;
      useConnectedPhone.setState({ id });
      toast.success(t("Phone connected"));
    } else {
      toast.info(t("Pairing ended. Scan a new code to try again."));
    }
    close();
  };

  return <>
    <Field label={t("Phone remote")} description={phone
      ? t("Connected until you leave Kinora or stop using the remote for 20 minutes.")
      : t("Control Kinora from a browser on the same home network.")}>
      <Button icon={Smartphone} disabled={busy || !!invitation} onClick={() => void (phone ? disconnectPhone(phone) : start())}>
        {phone ? t("Disconnect phone") : t("Pair phone")}
      </Button>
    </Field>
    {invitation && <Dialog open title={t("Pair phone")} onClose={close}
      footer={<>
        <Button onClick={close}>{t("Cancel")}</Button>
        {status?.state === "pending" && <Button variant="primary" disabled={busy}
          onClick={() => void confirm(invitation.id, status.code)}>{t("Codes match")}</Button>}
      </>}>
      <div className="space-y-3 text-center">
        {status?.state === "pending" ? <>
          <p>{t("Approve only if this code also appears on your phone.")}</p>
          <strong className="block text-4xl tracking-widest tabular-nums text-accent">{status.code}</strong>
        </> : <>
          <p>{t("Scan with your phone camera on the same network.")}</p>
          <QRCodeSVG value={invitation.url} size={210} marginSize={4} className="mx-auto max-w-full rounded-xl" />
          <p className="text-sm text-muted tabular-nums">{t("Code expires in {seconds} s", { seconds: status?.state === "scanning" ? status.seconds : 120 })}</p>
        </>}
        <p className="text-sm text-muted">{t("Use a trusted network. Remote buttons are sent over local HTTP without encryption.")}</p>
      </div>
    </Dialog>}
  </>;
}
