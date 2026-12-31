import { useEffect, useState } from "react";
import { Delete, LockKeyhole, UserRound } from "lucide-react";
import { useLoad } from "@/hooks/useLoad";
import { t } from "@/i18n";
import { isTv } from "@/lib/device";
import { profileId } from "@/lib/profile";
import { startRemote } from "@/lib/remote";
import { backend } from "@/services/backend";
import { PinField, pinError } from "./PinField";
import { Button, IconButton } from "./ui";

// Kept outside the router. No player, profile queries or update jobs mount
// until the local backend has verified the PIN and opened the profile.
export function UnlockProfile({openApp}:{openApp:()=>void}) {
  const {data} = useLoad(backend.profiles, []);
  const [pin, enter] = useState("");
  const [error, fail] = useState("");
  const [busy, setBusy] = useState(false);
  const remote = isTv();
  useEffect(() => {
    if (!remote) return;
    document.documentElement.classList.add("tv");
    const stop = startRemote();
    return () => { stop(); document.documentElement.classList.remove("tv"); };
  },[remote]);
  const unlock = async () => {
    if (busy || pin.length < 4) return;
    fail("");
    setBusy(true);
    enter("");
    try {
      await backend.unlockProfile(pin);
      window.__KINORA_LOCKED__ = false;
      openApp();
    } catch (e) { setBusy(false); fail(pinError(e)); }
  };
  const change = async (id:string) => {
    if (busy) return;
    setBusy(true);
    enter("");
    try { await backend.switchProfile(id,""); await backend.restartApp(); }
    catch (e) { setBusy(false); fail(pinError(e)); }
  };
  const name = data?.find(profile=>profile.id===profileId)?.name || t("Main profile");
  const others = data?.filter(profile=>profile.id!==profileId);
  return <main className="flex h-full flex-col overflow-y-auto p-6">
    <div className="m-auto w-full max-w-sm py-4">
      <LockKeyhole className="mb-5 text-accent" size={38} aria-hidden />
      <h1 className="mb-2 break-words text-3xl font-semibold tracking-tight">{name}</h1>
      <p className="mb-6 text-sm text-muted">{t("Unlock your Kinora profile to continue.")}</p>
      <form className="space-y-4" onSubmit={event => {event.preventDefault(); void unlock();}}>
        {remote ? <>
          <div className="rounded-xl border border-line bg-surface p-3 text-center tracking-widest" aria-label={t("Profile PIN")}>
            {"●".repeat(pin.length) || t("Profile PIN")}
          </div>
          <div className="grid grid-cols-3 gap-2">
            {["1","2","3","4","5","6","7","8","9"].map(digit=>
              <Button key={digit} autoFocus={digit==="1"} onClick={()=>enter(old=>(old+digit).slice(0,8))}>{digit}</Button>)}
            <Button onClick={()=>enter("")}>{t("Clear")}</Button>
            <Button onClick={()=>enter(old=>(old+"0").slice(0,8))}>0</Button>
            <IconButton icon={Delete} label={t("Delete last digit")} onClick={()=>enter(old=>old.slice(0,-1))} />
          </div>
        </> : <PinField focus label={t("Profile PIN")} value={pin} setValue={enter} />}
        {error && <p role="alert" className="text-sm text-danger">{error}</p>}
        <Button type="submit" className="w-full" variant="primary" disabled={busy || pin.length<4}>{t("Unlock profile")}</Button>
      </form>
      {!!others?.length && <div className="mt-6 grid gap-2 border-t border-line pt-5">
        <h2 className="mb-1 text-sm text-muted">{t("Switch profile")}</h2>
        {others.map(user=><Button key={user.id} className="justify-start" disabled={busy} icon={user.hasPin?LockKeyhole:UserRound}
          onClick={()=>void change(user.id)}><span className="truncate">{user.name||t("Main profile")}</span></Button>)}
      </div>}
    </div>
  </main>;
}
