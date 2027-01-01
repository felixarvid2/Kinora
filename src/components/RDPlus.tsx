import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Cloud, LoaderCircle } from "lucide-react";
import type { DebridConnection } from "@/hooks/useDebridConnection";
import { t } from "@/i18n";
import { backend } from "@/services/backend";
import type { AddonStream } from "@/services/openStreams";
import { availability, lookupError, providerName, sourceHashes, torrentHash } from "@/services/rdPlus";
import type { DebridProvider } from "@/types/api";
import { Button, TextInput } from "./ui";

export function RDPlusSettings({ provider, onChange, busy, setBusy }: {
  provider: DebridProvider;
  onChange: (provider: DebridProvider) => void;
  busy: boolean;
  setBusy: (busy: boolean) => void;
}) {
  const [error, setError] = useState("");
  const configure = async (enabled: boolean, form?: HTMLFormElement) => {
    const input = form?.elements.namedItem("dmmKey");
    const key = input instanceof HTMLInputElement ? input.value.trim() : "";
    if (input instanceof HTMLInputElement) input.value = "";
    const next = !enabled ? "off" : key ? "dmm" : "stremthru";
    setBusy(true);
    setError("");
    try {
      await backend.debridConfigure(enabled, key || undefined);
      onChange(next);
    } catch (e) {
      setError(lookupError(e, next));
    } finally { setBusy(false); }
  };
  return (
    <details className="rounded-xl border border-line p-3 text-sm" open={provider === "off" || undefined}>
      <summary className="cursor-pointer font-semibold">RD+ · {providerName(provider)}</summary>
      <form className="mt-3 space-y-3" onSubmit={(e) => { e.preventDefault(); void configure(true, e.currentTarget); }}>
        <p className="text-xs leading-relaxed text-muted">
          {t("RD+ marks torrents reported cached on Real-Debrid. A report can be out of date.")}
        </p>
        <label className="block font-medium">
          {t("Debrid Media Manager API key (optional)")}
          <TextInput className="mt-1 h-10 w-full" type="password" name="dmmKey" autoComplete="off"
            autoCapitalize="none" spellCheck={false} maxLength={1024} disabled={busy} />
        </label>
        <p className="text-xs leading-relaxed text-muted">
          {t("With a DMM sponsor key, Kinora sends torrent hashes and that key to Debrid Media Manager. Saving without a key sends hashes and your Real-Debrid token to stremthru.13377001.xyz.")}
        </p>
        {provider === "dmm" && <p className="text-xs text-muted">{t("Saving an empty field removes the saved DMM key and switches to StremThru.")}</p>}
        {error && <p role="alert" className="text-xs text-danger">{error}</p>}
        <div className="flex flex-wrap gap-2">
          <Button type="submit" variant="primary" icon={busy ? LoaderCircle : Cloud} disabled={busy}>
            {provider === "off" ? t("Enable RD+") : t("Save RD+")}
          </Button>
          {provider !== "off" && (
            <Button disabled={busy} onClick={() => void configure(false)}>{t("Disable RD+")}</Button>
          )}
        </div>
      </form>
    </details>
  );
}

export function useRDPlus(streams: AddonStream[] | null, connection: DebridConnection, location: string) {
  // A second wave for this episode shares outstanding hash lookups.
  // Leaving the title cancels them at the native HTTP boundary.
  const lookup = useRef<AbortController | null>(null);
  useEffect(() => {
    const controller = new AbortController();
    lookup.current = controller;
    return () => controller.abort();
  }, [location, connection]);
  const provider = connection?.provider;
  const hashes = useMemo(() => streams ? sourceHashes(streams) : [], [streams]);
  const [attempt, retry] = useState(0);
  const [result, setResult] = useState<{
    location: string; hashes: string[]; connection: DebridConnection; attempt: number; hits?: Set<string>; error?: string;
  }>();
  const enabled = !!provider && provider !== "off" && hashes.length > 0;
  useEffect(() => {
    if (!enabled) return;
    let active = true;
    availability(connection, hashes, lookup.current?.signal).then((hits) => {
      if (active) setResult({ location, hashes, connection, attempt, hits });
    }).catch((e) => {
      if (active) setResult({ location, hashes, connection, attempt, error: lookupError(e, provider) });
    });
    return () => { active = false; };
  }, [enabled, hashes, provider, attempt, connection, location]);
  const previous = enabled && result?.location === location && result.connection === connection && result.attempt === attempt ? result : null;
  const current = previous?.hashes === hashes ? previous : null;
  const cached = useCallback((stream: AddonStream) =>
    previous?.hits?.has(torrentHash(stream) ?? "") ?? false, [previous]);
  return { enabled, cached, loading: enabled && !current, error: current?.error, retry: () => retry((n) => n + 1) };
}
