// Plugins for the browser-only mock backend: one demo plugin, installable
// from any folder name.

import type { PluginOffer, PluginView } from "@/types/api";

const demo: PluginView = {
  id: "org.kinora.example.tvmaze",
  name: "TVmaze search (example)",
  version: "0.1.0",
  description: "An example plugin: searches TVmaze for TV shows.",
  author: "Kinora contributors",
  kind: "metadata-provider",
  enabled: true,
  requested: ["network:api.tvmaze.com", "network:static.tvmaze.com"],
  granted: [],
  status: "running",
  error: null,
};

let plugins: PluginView[] = [];

export function pluginCommand(command: string, a: Record<string, unknown>): unknown {
  switch (command) {
    case "list_plugins":
      return plugins;
    case "inspect_plugin": {
      const offer: PluginOffer = {
        path: String(a.path),
        manifest: { ...demo, api: "0.1", component: "plugin.wasm", permissions: { network: ["api.tvmaze.com", "static.tvmaze.com"] } },
        requested: demo.requested,
        installedVersion: plugins.find((p) => p.id === demo.id)?.version ?? null,
      };
      return offer;
    }
    case "install_plugin": {
      const p = { ...demo, granted: (a.granted as string[]).filter((g) => demo.requested.includes(g)) };
      plugins = [...plugins.filter((x) => x.id !== p.id), p];
      return p;
    }
    case "set_plugin_enabled": {
      plugins = plugins.map((p) => (p.id === a.id ? { ...p, enabled: Boolean(a.enabled), status: a.enabled ? "running" : "disabled" } : p));
      return plugins.find((p) => p.id === a.id);
    }
    case "remove_plugin":
      plugins = plugins.filter((p) => p.id !== a.id);
      return null;
  }
  return undefined;
}
