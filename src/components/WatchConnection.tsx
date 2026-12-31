import { useEffect, useRef, useState } from "react";
import { ExternalLink, Link2, Unlink } from "lucide-react";
import { t } from "@/i18n";
import { backend } from "@/services/backend";
import type { DeviceCode, Service } from "@/services/watchHistory";
import { Button, TextInput } from "./ui";
import { WatchComparison } from "./WatchComparison";

function explanation(cause: unknown) {
  switch (cause instanceof Error && cause.message) {
    case "watch_auth": return t("Access was denied or expired. Check your details and connect again.");
    case "watch_store": return t("Unlock the device keychain and try again.");
    case "watch_rate": return t("The service asked Kinora to slow down. Try again later.");
    case "watch_browser": return t("Could not open the browser.");
    case "watch_expired": return t("The code expired. Request a new one.");
    case "watch_match": return t("No unique match. Check the movie or season and its ID.");
    case "watch_changed": return t("The comparison expired or the history changed. Compare again.");
    case "watch_limit": return t("Too many entries for one comparison.");
    case "watch_uncertain": return t("The service did not confirm the update. Compare again before sending anything else.");
    default: return t("Could not read the watch history. Check your connection and try again.");
  }
}

export default function WatchConnection({ service }: { service: Service }) {
  const [username, setUsername] = useState<string | null>();
  const [client, setClient] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [grant, setGrant] = useState<DeviceCode>();
  const active = useRef(true);
  const codeId = useRef<string | null>(null);
  const anime = service === "anilist";
  const label = anime ? "AniList" : "Trakt";
  const redirect = anime ? "https://anilist.co/api/v2/oauth/pin" : "urn:ietf:wg:oauth:2.0:oob";

  function cancel() {
    const id = codeId.current;
    codeId.current = null;
    if (id) void backend.watchAccounts({ action: "cancel", id }).catch(() => {});
  }

  useEffect(() => {
    let current = true;
    active.current = true;
    void backend.watchAccounts({ action: "status" }).then(
      accounts => { if (current) setUsername(accounts[service]); },
      cause => { if (current) setError(explanation(cause)); },
    );
    return () => { current = false; active.current = false; cancel(); };
  }, [service]);

  useEffect(() => {
    if (!grant) return;
    let current = true;
    const timer = setTimeout(async () => {
      try {
        const response = await backend.watchAccounts({ action: "traktPoll", id: grant.id });
        if (!current || codeId.current !== grant.id) return;
        if ("waitMs" in response) {
          setGrant({ ...grant, waitMs: response.waitMs });
        } else {
          codeId.current = null;
          setGrant(undefined);
          setUsername(response.name);
          setClient("");
          setError("");
        }
      } catch (e) {
        if (current) { cancel(); setGrant(undefined); setError(explanation(e)); }
      }
    }, grant.waitMs);
    return () => { current = false; clearTimeout(timer); };
  }, [grant]);

  async function run(work: () => Promise<unknown>) {
    setBusy(true);
    setError("");
    try { await work(); }
    catch (e) { setError(explanation(e)); }
    finally { setBusy(false); }
  }

  return (
    <div className="space-y-4 text-sm leading-relaxed">
      {username === undefined ? !error && <p>{t("Loading…")}</p> : username ? (
        <>
          <div className="flex flex-wrap items-center justify-between gap-2">
            <p className="min-w-0 break-words">{t("Connected as {name}", { name: username })}</p>
            <Button icon={Unlink} disabled={busy} onClick={() => void run(async () => {
              await backend.watchAccounts({ action: "disconnect", service });
              setUsername(null);
            })}>{t("Disconnect")}</Button>
          </div>
          <WatchComparison service={service} busy={busy} run={run} />
          <p className="border-t border-line pt-3 text-xs text-muted">
            {t("Disconnect removes access from this profile. You can also revoke access in your {service} settings.", { service: label })}
          </p>
        </>
      ) : grant ? (
        <div className="space-y-4 text-center">
          <p>{t("Enter this code at auth.trakt.tv/activate.")}</p>
          <p className="select-text font-mono text-3xl tracking-widest text-accent">{grant.code}</p>
          <div className="flex flex-wrap justify-center gap-2">
            <Button variant="primary" icon={ExternalLink} disabled={busy}
              onClick={() => void run(() => backend.watchAccounts({ action: "activate", service }))}>
              {t("Open Trakt")}
            </Button>
            <Button onClick={() => { cancel(); setGrant(undefined); setError(""); }}>{t("Cancel")}</Button>
          </div>
        </div>
      ) : (
        <>
          <p className="text-muted">{t("Compare one title at a time. Kinora asks before changing either history. Access tokens stay in this profile’s device keychain.")}</p>
          <div className="space-y-2 rounded-xl bg-surface-2 p-3">
            <p>{t("Register a personal app with {service}. Use this redirect URL.", { service: label })}</p>
            <code className="block select-text break-all text-xs">{redirect}</code>
            <Button icon={ExternalLink} variant="ghost" className="pl-0 text-accent" disabled={busy}
              onClick={() => void run(() => backend.watchAccounts({ action: "register", service }))}>
              {t("Open developer settings")}
            </Button>
          </div>
          <form className="space-y-3" onSubmit={e => {
            e.preventDefault();
            void run(async () => {
              if (anime) await backend.watchAccounts({ action: "activate", service, clientId: Number(client) });
              else {
                const code = await backend.watchAccounts({ action: "traktCode", clientId: client.trim() });
                codeId.current = code.id;
                if (active.current) setGrant(code);
                else cancel();
              }
            });
          }}>
            <label className="block">
              {t("Client ID")}
              <TextInput className="mt-1 h-11 w-full" value={client} onChange={e => setClient(e.target.value)}
                maxLength={anime ? 10 : 128} inputMode={anime ? "numeric" : "text"} spellCheck={false}
                autoCapitalize="none" autoComplete="off" disabled={busy} required />
            </label>
            <Button type="submit" variant={anime ? "secondary" : "primary"}
              disabled={busy || (anime ? !/^[1-9]\d{0,9}$/.test(client) : client.trim().length < 8)}>
              {anime ? t("Get AniList token") : t("Request Trakt code")}
            </Button>
          </form>
          {anime && (
            <form className="space-y-3 border-t border-line pt-3" onSubmit={e => {
              e.preventDefault();
              const field = e.currentTarget.elements.namedItem("token") as HTMLInputElement;
              const token = field.value.trim();
              field.value = "";
              void run(async () => {
                const result = await backend.watchAccounts({ action: "connectAnime", token });
                setUsername(result.name);
                setClient("");
              });
            }}>
              <label className="block">
                {t("AniList access token")}
                <TextInput className="mt-1 h-11 w-full" type="password" name="token" autoComplete="off"
                  autoCapitalize="none" spellCheck={false} maxLength={8192} required disabled={busy} />
              </label>
              <Button icon={Link2} type="submit" variant="primary" disabled={busy}>{t("Connect")}</Button>
            </form>
          )}
        </>
      )}
      {error && <p role="alert" className="text-danger">{error}</p>}
    </div>
  );
}
