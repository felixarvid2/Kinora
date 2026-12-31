import { useState } from "react";
import { Button, Field, Select, TextInput } from "@/components/ui";
import { Dialog } from "./Dialog";
import { PinField, pinError } from "./PinField";
import { profileId } from "@/lib/profile";
import { useLoad } from "@/hooks/useLoad";
import { backend } from "@/services/backend";
import { toast } from "@/stores/toasts";
import { t } from "@/i18n";

export function Profiles() {
  const { data, reload } = useLoad(backend.profiles, []);
  const [id, select] = useState(profileId);
  const [name, rename] = useState("");
  const [busy, setBusy] = useState(false);
  const [dialog, show] = useState<"change"|"remove">();
  if (!data) return null;
  const hasPin = !!data.find(p=>p.id===profileId)?.hasPin;
  const change = async () => {
    setBusy(true);
    try {
      await backend.switchProfile(id === "new" ? null : id, name.trim());
      await backend.restartApp();
    } catch (e) { toast.error((e as Error).message); setBusy(false); }
  };
  return <>
  <Field label={t("Local profile")} description={t("Each profile has its own library, settings, downloads and history. Switching restarts Kinora.")}>
    <div className="flex flex-wrap items-center gap-2">
      <Select label={t("Local profile")} value={id} onChange={select}
        options={[...data.map(p => ({ value: p.id, label: p.name || t("Main profile") })), { value: "new", label: t("Create profile") }]} />
      {id === "new" && <TextInput value={name} onChange={e => rename(e.target.value)} maxLength={40} placeholder={t("Profile name")} aria-label={t("Profile name")} />}
      {id !== profileId && <Button disabled={busy || (id === "new" && !name.trim())} onClick={() => void change()}>{t("Switch and restart")}</Button>}
    </div>
  </Field>
  <Field label={t("Profile PIN")} description={t("Ask for a PIN when opening this profile. People with access to the files on this device can still read them.")}>
    <div className="flex flex-wrap gap-2">
      {hasPin && <Button onClick={()=>void backend.restartApp().catch(e=>toast.error(e.message))}>{t("Lock and restart")}</Button>}
      <Button onClick={()=>show("change")}>{hasPin?t("Change PIN"):t("Set PIN")}</Button>
      {hasPin && <Button variant="ghost" onClick={()=>show("remove")}>{t("Remove PIN")}</Button>}
    </div>
  </Field>
  {dialog && <PinEditor hasPin={hasPin} remove={dialog==="remove"} close={()=>show(undefined)}
    done={()=>{show(undefined); void reload();}} />}
  </>;
}

function PinEditor({hasPin,remove,close,done}: {hasPin:boolean;remove:boolean;close:()=>void;done:()=>void}) {
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const [confirm, setConfirm] = useState("");
  const [error, fail] = useState("");
  const [busy, setBusy] = useState(false);
  const title = remove ? t("Remove PIN") : hasPin ? t("Change PIN") : t("Set PIN");
  const save = async () => {
    if (busy) return;
    if (!remove && next !== confirm) { fail(t("The new PINs do not match.")); return; }
    fail("");
    setBusy(true);
    try {
      await backend.changeProfilePin(current,remove?null:next);
      done();
    } catch (e) { setCurrent(""); setBusy(false); fail(pinError(e)); }
  };
  return <Dialog open title={title} onClose={close}>
    <form className="space-y-4" onSubmit={e=>{e.preventDefault(); void save();}}>
      {hasPin && <PinField focus value={current} label={t("Current PIN")} setValue={setCurrent} />}
      {!remove && <>
        <p className="text-sm text-muted">{t("Use 4 to 8 digits.")}</p>
        <PinField focus={!hasPin} value={next} label={t("New PIN")} setValue={setNext} />
        <PinField value={confirm} label={t("Repeat new PIN")} setValue={setConfirm} />
      </>}
      {error && <p role="alert" className="text-sm text-danger">{error}</p>}
      <div className="flex justify-end gap-3">
        <Button onClick={close}>{t("Cancel")}</Button>
        <Button type="submit" variant={remove?"danger":"primary"} disabled={busy || (hasPin && current.length<4) ||
          (!remove && (next.length<4 || confirm.length<4))}>{remove?t("Remove PIN"):t("Save PIN")}</Button>
      </div>
    </form>
  </Dialog>;
}
