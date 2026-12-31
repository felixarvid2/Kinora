import { t } from "@/i18n";
import { TextInput } from "./ui";

export function pinError(e: unknown) {
  switch ((e as Error)?.message) {
    case "pin_wrong": return t("Incorrect PIN. Try again.");
    case "pin_wait": return t("Wait before trying again. Repeated attempts can lock the profile for up to five minutes.");
    case "pin_format": return t("Use 4 to 8 digits.");
    default: return t("The profile lock is unavailable.");
  }
}

export function PinField({ label, value, setValue, focus }: {
  label:string; value:string; setValue:(value:string)=>void; focus?:boolean;
}) {
  return <label className="block text-sm">
    {label}
    <TextInput className="mt-1.5 block w-full tracking-widest" aria-label={label} type="password"
      value={value} inputMode="numeric" pattern="[0-9]{4,8}" maxLength={8} required
      autoFocus={focus} autoComplete="off" onChange={e=>setValue(e.target.value.replace(/[^0-9]/g,""))} />
  </label>;
}
