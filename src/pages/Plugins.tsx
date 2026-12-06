// Installed plugins: install from a folder with the permissions the user
// ticks, turn on and off, remove.

import { useCallback, useEffect, useState } from "react";
import { Globe, Puzzle, Trash2, Upload } from "lucide-react";
import { Button, EmptyState, PageHeader, Toggle } from "@/components/ui";
import { Dialog } from "@/components/Dialog";
import { backend, pickFolder } from "@/services/backend";
import { toast } from "@/stores/toasts";
import type { PluginOffer, PluginView } from "@/types/api";

/** A permission string as a sentence for the install dialog. */
export function describePermission(p: string): string {
  const [kind, ...rest] = p.split(":");
  const value = rest.join(":");
  if (kind === "network") return `Send requests to ${value}`;
  return p;
}

export function describePluginStatus(p: Pick<PluginView, "status" | "error">): string {
  switch (p.status) {
    case "running":
      return "Running";
    case "disabled":
      return "Turned off";
    case "failed":
      return `Not running · ${p.error ?? "it could not be loaded"}`;
  }
}

export function PluginsPage() {
  const [plugins, setPlugins] = useState<PluginView[] | null>(null);
  const [offer, setOffer] = useState<PluginOffer | null>(null);

  const load = useCallback(() => {
    void backend
      .listPlugins()
      .then(setPlugins)
      .catch((e: Error) => {
        setPlugins([]);
        toast.error(e.message);
      });
  }, []);
  useEffect(load, [load]);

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
      Install plugin…
    </Button>
  );

  return (
    <>
      <PageHeader title="Plugins" subtitle="Extend Kinora without changing its core." actions={plugins?.length ? install : undefined} />
      <p className="mb-6 max-w-2xl text-sm leading-relaxed text-muted">
        Plugins are sandboxed WebAssembly components. They cannot read or write your files, and they reach only the
        network hosts you allow when installing them. Metadata plugins add their results to “Fix match”.
      </p>
      {plugins && plugins.length === 0 && (
        <EmptyState icon={Puzzle} title="No plugins installed" action={install}>
          Choose a folder that holds a <code>kinora-plugin.toml</code> and its component. You see what it asks for before anything is
          installed.
        </EmptyState>
      )}
      {plugins && plugins.length > 0 && (
        <ul aria-label="Installed plugins" className="space-y-3">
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
    if (!window.confirm(`Remove ${p.name}? Its files are deleted.`)) return;
    try {
      await backend.removePlugin(p.id);
      toast.success(`${p.name} removed`);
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
            {p.id}
            {p.author ? ` · ${p.author}` : ""}
          </div>
          {p.description && <p className="mt-2 text-sm text-muted">{p.description}</p>}
          <p className={p.status === "failed" ? "mt-2 text-xs text-danger" : "mt-2 text-xs text-faint"}>{describePluginStatus(p)}</p>
          <ul aria-label="Permissions" className="mt-2 space-y-1 text-xs">
            {p.requested.length === 0 && <li className="text-faint">Asks for no permissions</li>}
            {p.requested.map((perm) => (
              <li key={perm} className="flex items-center gap-1.5 text-muted">
                <Globe size={12} aria-hidden />
                {describePermission(perm)} · {p.granted.includes(perm) ? "allowed" : "not allowed"}
              </li>
            ))}
          </ul>
        </div>
        <div className="flex shrink-0 items-center gap-2">
          <Toggle label="On" checked={p.enabled} onChange={(v) => void setEnabled(v)} />
          <Button variant="ghost" icon={Trash2} aria-label={`Remove ${p.name}`} onClick={() => void remove()} />
        </div>
      </div>
    </li>
  );
}

function InstallDialog({ offer, onClose, onInstalled }: { offer: PluginOffer | null; onClose: () => void; onInstalled: () => void }) {
  const [granted, setGranted] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  useEffect(() => setGranted([]), [offer]);
  if (!offer) return <Dialog open={false} title="Install plugin" onClose={onClose}>{null}</Dialog>;
  const m = offer.manifest;
  const install = async () => {
    setBusy(true);
    try {
      const p = await backend.installPlugin(offer.path, granted);
      toast.success(`${p.name} installed`);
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
      title={`Install ${m.name}`}
      onClose={onClose}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="primary" disabled={busy} onClick={() => void install()}>
            {offer.installedVersion ? `Update from ${offer.installedVersion}` : "Install"}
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
          <legend className="mb-2 font-medium">It asks to</legend>
          {offer.requested.length === 0 && <p className="text-muted">Nothing: it gets no network access and no files.</p>}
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
          {offer.requested.length > 0 && (
            <p className="mt-3 text-xs text-faint">Nothing is allowed unless you tick it. Plugins never get access to your files.</p>
          )}
        </fieldset>
      </div>
    </Dialog>
  );
}
