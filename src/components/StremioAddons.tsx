import { useEffect, useState } from "react";
import { Check, Cloud, LoaderCircle, Plus, Trash2 } from "lucide-react";
import { t } from "@/i18n";
import { backend } from "@/services/backend";
import { addonError } from "@/services/stremio";
import type { StremioAddon } from "@/types/api";
import { Button, IconButton, TextInput } from "./ui";

export function StremioAddons({ connected, connect }: {
  connected?: boolean; connect: () => void;
}) {
  const [list, setList] = useState<StremioAddon[]>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => {
    let active = true;
    backend.stremioList().then((items) => {
      if (active) setList(items);
    }).catch((e) => {
      if (active) { setList([]); setError(addonError(e)); }
    });
    return () => { active = false; };
  }, []);

  const change = async (result: Promise<StremioAddon[]>) => {
    setBusy(true);
    setError("");
    try {
      setList(await result);
    } catch (e) { setError(addonError(e)); }
    finally { setBusy(false); }
  };
  const enabled = list?.some((a) => a.torrentio);
  return (
    <div className="space-y-4 text-sm">
      <div className="space-y-3 rounded-xl border border-line bg-surface-2 p-4">
        <div className="flex items-center gap-2 font-semibold">
          <Cloud size={18} className="text-accent" /> Torrentio
          <span className="rounded-full bg-emerald-400/15 px-2 py-0.5 text-xs text-emerald-400">RD+</span>
        </div>
        <p className="text-xs leading-relaxed text-muted">{t("Torrentio shows reported Real-Debrid cache hits in Sources. No DMM key or StremThru setup is needed.")}</p>
        <p className="text-xs leading-relaxed text-muted">{t("Enabling this shares your Real-Debrid API token, IMDb IDs and episode numbers with torrentio.strem.fun. Only enable it if you trust Torrentio.")}</p>
        {connected === undefined || !list ? (
          <p role="status">{t("Loading…")}</p>
        ) : !connected ? (
          <Button icon={Cloud} variant="primary" onClick={connect}>{t("Connect Real-Debrid")}</Button>
        ) : enabled ? (
          <p className="flex items-center gap-2 text-emerald-400"><Check size={16} />{t("Torrentio is enabled")}</p>
        ) : (
          <Button className="w-full h-auto! min-h-10 whitespace-normal! py-2" disabled={busy} icon={busy ? LoaderCircle : Plus} variant="primary" onClick={() => void change(backend.stremioInstall(null))}>
            {t("Enable Torrentio with Real-Debrid")}
          </Button>
        )}
      </div>
      {error && <p role="alert" className="text-danger">{error}</p>}
      {list?.map((addon) => (
        <div key={addon.id} className="flex items-center gap-2 border-b border-line pb-3">
          <div className="min-w-0 flex-1">
            <p className="truncate font-medium">{addon.name}</p>
            <p className="truncate text-xs text-muted">{addon.host} · {addon.types.map((k) => k === "movie" ? t("Movies") : t("TV Shows")).join(", ")}</p>
          </div>
          <IconButton icon={Trash2} label={t("Remove {name}", { name: addon.name })} disabled={busy} onClick={() => void change(backend.stremioRemove(addon.id))} />
        </div>
      ))}
      <form className="space-y-3" onSubmit={(event) => {
        event.preventDefault();
        const field = event.currentTarget.elements.namedItem("manifest") as HTMLInputElement;
        const url = field.value.trim();
        field.value = "";
        if (url) void change(backend.stremioInstall(url));
      }}>
        <label className="block font-medium">{t("Stremio manifest link")}
          <TextInput name="manifest" required type="password" autoComplete="off" autoCapitalize="none" spellCheck={false}
            placeholder="https://…/manifest.json" maxLength={4096} className="mt-2 w-full" disabled={busy} />
        </label>
        <p className="text-xs leading-relaxed text-muted">{t("Use a trusted stream add-on. Kinora stores its link in the device keychain and sends it the IMDb ID and episode number when looking up sources.")}</p>
        <Button type="submit" disabled={busy || !list} icon={Plus}>{t("Install add-on")}</Button>
      </form>
    </div>
  );
}
