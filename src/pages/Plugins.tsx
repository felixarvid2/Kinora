// Installed plugins: install from a folder with the permissions the user
// ticks, turn on and off, remove.

import { useEffect, useState } from "react";
import { Globe, Puzzle, Trash2, Upload } from "lucide-react";
import { Button, EmptyState, ErrorState, PageHeader, Toggle } from "@/components/ui";
import { Dialog } from "@/components/Dialog";
import { backend, pickFolder } from "@/services/backend";
import { useLoad } from "@/hooks/useLoad";
import { toast } from "@/stores/toasts";
import type { PluginKind, PluginOffer, PluginView } from "@/types/api";
import { t } from "@/i18n";

/** What a plugin does, in a word or two. */
function kindLabel(kind: PluginKind): string {
  return kind === "stream-provider"
    ? t("Streams")
    : kind === "subtitle-provider"
      ? t("Subtitles")
      : kind === "item-actions"
        ? t("Item actions")
        : t("Metadata");
}

/** A permission string as a sentence for the install dialog. */
export function describePermission(p: string): string {
  const [kind, ...rest] = p.split(":");
  const value = rest.join(":");
  if (kind === "network") {
    return value === "*" ? t("Send requests to any site") : t("Send requests to {host}", { host: value });
  }
  return p;
}

export function describePluginStatus(p: Pick<PluginView, "status" | "error">): string {
  switch (p.status) {
    case "running":
      return t("Running");
    case "disabled":
      return t("Turned off");
    case "failed":
      return t("Not running · {reason}", { reason: p.error ?? t("it could not be loaded") });
  }
}

export function PluginsPage() {
  const { data: plugins, error, reload } = useLoad(backend.listPlugins, []);
  const load = () => void reload();
  const [offer, setOffer] = useState<PluginOffer | null>(null);

  const choose = async () => {
    const path = await pickFolder();
    if (!path) return;
    try {
      setOffer(await backend.inspectPlugin(path));
    } catch (e) {
      toast.error((e as Error).message);
    }
  };

  const install = (
    <Button variant="primary" icon={Upload} onClick={() => void choose()}>
      {t("Install plugin…")}
    </Button>
  );

  return (
    <>
      <PageHeader title={t("Plugins")} subtitle={t("Extend Kinora without changing its core.")} actions={plugins?.length ? install : undefined} />
      <p className="mb-6 max-w-2xl text-sm leading-relaxed text-muted">
        {t("Metadata, subtitle and item action plugins are sandboxed WebAssembly components: they cannot read your files, and they reach only the network hosts you allow when installing them. Stream plugins are scripts that run inside Kinora itself, outside that sandbox.")}{" "}
        {t("Stream plugins add catalogs and streams to “{button}”.", { button: t("Streams") })}{" "}
        {t("Metadata plugins add their results to “{button}”.", { button: t("Fix match") })}{" "}
        {t("Subtitle plugins are asked from “{item}” in the player's subtitle menu.", { item: t("Find subtitles…") })}{" "}
        {t("Item action plugins add actions to the {button} menu on a title's page.", { button: t("Plugin actions") })}
      </p>
      {error && <ErrorState error={error} onRetry={reload} />}
      {plugins && plugins.length === 0 && (
        <EmptyState icon={Puzzle} title={t("No plugins installed")} action={install}>
          {t("Choose a folder that holds a {file} and its component.")
            .split(/(\{file\})/)
            .map((part, i) => (part === "{file}" ? <code key={i}>kinora-plugin.toml</code> : part))}{" "}
          {t("You see what it asks for before anything is installed.")}
        </EmptyState>
      )}
      {plugins && plugins.length > 0 && (
        <ul aria-label={t("Installed plugins")} className="space-y-3">
          {plugins.map((p) => (
            <PluginRow key={p.id} plugin={p} onChanged={load} />
          ))}
        </ul>
      )}
      <InstallDialog offer={offer} onClose={() => setOffer(null)} onInstalled={() => { setOffer(null); load(); }} />
    </>
  );
}

function PluginRow({ plugin: p, onChanged }: { plugin: PluginView; onChanged: () => void }) {
  const setEnabled = async (enabled: boolean) => {
    try {
      await backend.setPluginEnabled(p.id, enabled);
    } catch (e) {
      toast.error((e as Error).message);
    }
    onChanged();
  };
  const remove = async () => {
    if (!window.confirm(t("Remove {name}? Its files are deleted.", { name: p.name }))) return;
    try {
      await backend.removePlugin(p.id);
      toast.success(t("{name} removed", { name: p.name }));
    } catch (e) {
      toast.error((e as Error).message);
    }
    onChanged();
  };
  return (
    <li aria-label={p.name} className="rounded-2xl border border-line bg-surface p-5">
      <div className="flex items-start justify-between gap-4">
        <div className="min-w-0">
          <div className="flex items-baseline gap-2">
            <h3 className="truncate font-semibold">{p.name}</h3>
            <span className="text-xs text-faint">{p.version}</span>
          </div>
          <div className="text-xs text-muted">
            {kindLabel(p.kind)} · {p.id}
            {p.author ? ` · ${p.author}` : ""}
          </div>
          {p.description && <p className="mt-2 text-sm text-muted">{p.description}</p>}
          <p className={p.status === "failed" ? "mt-2 text-xs text-danger" : "mt-2 text-xs text-faint"}>{describePluginStatus(p)}</p>
          <ul aria-label={t("Permissions")} className="mt-2 space-y-1 text-xs">
            {p.requested.length === 0 && <li className="text-faint">{t("Asks for no permissions")}</li>}
            {p.requested.map((perm) => (
              <li key={perm} className="flex items-center gap-1.5 text-muted">
                <Globe size={12} aria-hidden />
                {describePermission(perm)} · {p.granted.includes(perm) ? t("allowed") : t("not allowed")}
              </li>
            ))}
          </ul>
        </div>
        <div className="flex shrink-0 items-center gap-2">
          <Toggle label={t("On")} checked={p.enabled} onChange={(v) => void setEnabled(v)} />
          <Button variant="ghost" icon={Trash2} aria-label={t("Remove {name}", { name: p.name })} onClick={() => void remove()} />
        </div>
      </div>
    </li>
  );
}

function InstallDialog({ offer, onClose, onInstalled }: { offer: PluginOffer | null; onClose: () => void; onInstalled: () => void }) {
  const [granted, setGranted] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  useEffect(() => setGranted([]), [offer]);
  if (!offer) return <Dialog open={false} title={t("Install plugin")} onClose={onClose}>{null}</Dialog>;
  const m = offer.manifest;
  // Its script runs in this page: the sandbox and its promises are not for it.
  const inPage = m.kind === "stream-provider";
  const install = async () => {
    setBusy(true);
    try {
      const p = await backend.installPlugin(offer.path, offer.manifest.id, granted);
      toast.success(t("{name} installed", { name: p.name }));
      onInstalled();
    } catch (e) {
      toast.error((e as Error).message);
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      open
      title={t("Install {name}", { name: m.name })}
      onClose={onClose}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button variant="primary" disabled={busy} onClick={() => void install()}>
            {offer.installedVersion ? t("Update from {version}", { version: offer.installedVersion }) : t("Install")}
          </Button>
        </>
      }
    >
      <div className="space-y-4 text-sm">
        <div>
          <div className="font-semibold">
            {m.name} <span className="text-xs font-normal text-faint">{m.version}</span>
          </div>
          <div className="text-xs text-muted">
            {m.id}
            {m.author ? ` · ${m.author}` : ""}
          </div>
          {m.description && <p className="mt-2 text-muted">{m.description}</p>}
        </div>
        <fieldset>
          <legend className="mb-2 font-medium">{t("It asks to")}</legend>
          {offer.requested.length === 0 && !inPage && <p className="text-muted">{t("Nothing: it gets no network access and no files.")}</p>}
          <ul className="space-y-2">
            {offer.requested.map((perm) => (
              <li key={perm}>
                <label className="flex items-center gap-2">
                  <input
                    type="checkbox"
                    checked={granted.includes(perm)}
                    onChange={(e) => setGranted((g) => (e.target.checked ? [...g, perm] : g.filter((x) => x !== perm)))}
                  />
                  {describePermission(perm)}
                </label>
              </li>
            ))}
          </ul>
          {offer.requested.length > 0 && !inPage && (
            <p className="mt-3 text-xs text-faint">{t("Nothing is allowed unless you tick it. Plugins never get access to your files.")}</p>
          )}
        </fieldset>
        {inPage && (
          <p role="note" className="rounded-lg border border-line p-3 leading-relaxed">
            {t("A stream plugin runs inside Kinora, not in a sandbox: it can do what Kinora can, also with your files. Install it only if you trust whoever made it.")}
          </p>
        )}
      </div>
    </Dialog>
  );
}
