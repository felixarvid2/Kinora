import { useState } from "react";
import { Button, Field, Select, TextInput } from "@/components/ui";
import { profileId } from "@/lib/profile";
import { useLoad } from "@/hooks/useLoad";
import { backend } from "@/services/backend";
import { toast } from "@/stores/toasts";
import { t } from "@/i18n";

export function Profiles() {
  const { data } = useLoad(backend.profiles, []);
  const [id, select] = useState(profileId);
  const [name, rename] = useState("");
  const [busy, setBusy] = useState(false);
  if (!data) return null;
  const change = async () => {
    setBusy(true);
    try {
      await backend.switchProfile(id === "new" ? null : id, name.trim());
      await backend.restartApp();
    } catch (e) { toast.error((e as Error).message); setBusy(false); }
  };
  return <Field label={t("Local profile")} description={t("Each profile has its own library, settings, downloads and history. Switching restarts Kinora.")}>
    <div className="flex flex-wrap items-center gap-2">
      <Select label={t("Local profile")} value={id} onChange={select}
        options={[...data.map(p => ({ value: p.id, label: p.name || t("Main profile") })), { value: "new", label: t("Create profile") }]} />
      {id === "new" && <TextInput value={name} onChange={e => rename(e.target.value)} maxLength={40} placeholder={t("Profile name")} aria-label={t("Profile name")} />}
      {id !== profileId && <Button disabled={busy || (id === "new" && !name.trim())} onClick={() => void change()}>{t("Switch and restart")}</Button>}
    </div>
  </Field>;
}
