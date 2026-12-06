// Actions item action plugins offer on an item's page. A message is shown
// as it is; a link opens in the browser only after the user has seen the
// address and agreed.

import { useEffect, useState } from "react";
import { ExternalLink, Puzzle } from "lucide-react";
import { Dialog } from "./Dialog";
import { MenuLabel, Popover } from "./Popover";
import { Button, IconButton } from "./ui";
import { backend } from "@/services/backend";
import { toast } from "@/stores/toasts";
import type { PluginAction } from "@/types/api";
import { t } from "@/i18n";

type Shown = { pluginName: string } & ({ type: "message"; text: string } | { type: "link"; url: string });

export function PluginActions({ itemId }: { itemId: number }) {
  const [actions, setActions] = useState<PluginAction[]>([]);
  const [busy, setBusy] = useState(false);
  const [shown, setShown] = useState<Shown | null>(null);

  useEffect(() => {
    let live = true;
    setActions([]);
    backend
      .pluginItemActions(itemId)
      .then((a) => live && setActions(a))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [itemId]);

  if (actions.length === 0) return null;

  const run = async (a: PluginAction) => {
    setBusy(true);
    try {
      const outcome = await backend.runPluginItemAction(a.plugin, a.id, itemId);
      if (outcome.type === "openUrl") setShown({ pluginName: a.pluginName, type: "link", url: outcome.value });
      else if (outcome.value) setShown({ pluginName: a.pluginName, type: "message", text: outcome.value });
      else toast.success(t("Done"));
    } catch (e) {
      toast.error((e as Error).message);
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <Popover
        side="bottom"
        align="right"
        trigger={(open, toggle) => <IconButton icon={Puzzle} label={t("Plugin actions")} active={open} disabled={busy} onClick={toggle} />}
      >
        {(close) => (
          <div role="menu" aria-label={t("Plugin actions")} className="w-72">
            <MenuLabel>{t("Plugins")}</MenuLabel>
            {actions.map((a) => (
              <button
                key={`${a.plugin}/${a.id}`}
                type="button"
                role="menuitem"
                onClick={() => { close(); void run(a); }}
                className="flex w-full items-center gap-2.5 rounded-lg px-2.5 py-2 text-left text-sm text-muted transition-colors hover:bg-surface-3 hover:text-fg"
              >
                <span className="flex-1 truncate">{a.label}</span>
                <span className="text-xs text-faint">{a.pluginName}</span>
              </button>
            ))}
          </div>
        )}
      </Popover>
      <Dialog
        open={shown !== null}
        title={shown?.type === "link" ? t("Open this link?") : (shown?.pluginName ?? "")}
        onClose={() => setShown(null)}
        footer={
          shown?.type === "link" ? (
            <>
              <Button variant="ghost" onClick={() => setShown(null)}>{t("Cancel")}</Button>
              <Button
                variant="primary"
                icon={ExternalLink}
                onClick={async () => {
                  const url = shown.url;
                  setShown(null);
                  try {
                    await backend.openPluginLink(url);
                  } catch (e) {
                    toast.error((e as Error).message);
                  }
                }}
              >
                {t("Open link")}
              </Button>
            </>
          ) : (
            <Button onClick={() => setShown(null)}>{t("OK")}</Button>
          )
        }
      >
        {shown?.type === "link" ? (
          <div className="space-y-3 text-sm">
            <p>{t("{plugin} wants to open this page in your browser:", { plugin: shown.pluginName })}</p>
            <p className="rounded-lg bg-surface-2 px-3 py-2 font-mono text-xs break-all" aria-label={t("Address")}>{shown.url}</p>
          </div>
        ) : (
          <p className="text-sm whitespace-pre-line">{shown?.type === "message" ? shown.text : ""}</p>
        )}
      </Dialog>
    </>
  );
}
