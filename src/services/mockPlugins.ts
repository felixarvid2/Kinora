// Plugins for the browser-only mock backend: one demo plugin, installable
// from any folder name.

import type { BundledPlugin, PluginOffer, PluginView, StreamPluginInfo } from "@/types/api";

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

const bundled: PluginView = {
  id: "org.kinora.open-streams",
  name: "Open Streams",
  version: "0.1.0",
  description: "Internet Archive films and series, torrent indexers, subtitles and pages you add.",
  author: "Kinora",
  kind: "stream-provider",
  enabled: true,
  requested: ["network:*"],
  granted: ["network:*"],
  status: "running",
  error: null,
};

/** What the preview's Open Streams runs: catalogs with nothing in them. */
const EMPTY_STREAMS = `var KinoraOpenStreamsPlugin = { create: () => ({
  manifest: () => ({ id: "org.kinora.open-streams", name: "Open Streams", version: "0.1.0", types: ["movie"], resources: ["catalog"],
    catalogs: [{ type: "movie", id: "movies-popular", name: "Popular Movies" }] }),
  catalog: async () => ({ metas: [] }),
  meta: async () => ({}),
  streams: async () => ({ streams: [] }),
  listSources: () => ({ sources: [] }),
}) };`;
let streamPluginScript = "";
let streamPluginPage: { status: number; url: string; contentType: string | null; body: string } = {
  status: 404,
  url: "",
  contentType: null,
  body: JSON.stringify({ error: "not in the mock" }),
};

/** Tests can seed a stream plugin in the browser preview. */
export function setMockStreamPlugin(info: StreamPluginInfo | null, script = "") {
  streamPlugins = info ? [info] : [];
  streamPluginScript = script;
}

/** The script as the function the app would serve it as. */
export function mockPluginFactory(script: string) {
  return new Function("host", `${script}\nreturn KinoraOpenStreamsPlugin;`) as (host: unknown) => unknown;
}

let streamPlugins: StreamPluginInfo[] = [];

export function pluginCommand(command: string, a: Record<string, unknown>): unknown {
  switch (command) {
    case "list_plugins":
      return plugins;
    case "bundled_plugin": {
      const { id, name, version, description, author, kind } = bundled;
      const offer: BundledPlugin = {
        manifest: { id, name, version, description, author, kind, api: "0.1", component: "plugin.js", permissions: { network: ["*"] } },
        requested: bundled.requested,
        installed: plugins.find((p) => p.id === id) ?? null,
        newer: false,
      };
      return offer;
    }
    case "install_bundled_plugin":
      plugins = [...plugins.filter((p) => p.id !== bundled.id), bundled];
      setMockStreamPlugin(bundled, EMPTY_STREAMS);
      return bundled;
    case "stream_plugins":
      return streamPlugins;
    case "stream_plugin_script":
      if (!streamPlugins.some((p) => p.id === a.id)) throw new Error("the plugin is not running");
      return streamPluginScript;
    case "stream_plugin_fetch":
      return streamPluginPage;
    case "inspect_stream_torrent":
      throw new Error("The browser preview cannot inspect torrent metadata.");
    case "torrent_readiness":
      return null;
    case "stream_plugin_torrent":
      return { url: "http://127.0.0.1:9/torrent", filename: "mock.mkv", size: 100 };
    case "load_stream_subtitle":
      return "(browser preview)/subtitles/mock.srt";
    case "set_mock_stream_plugin": {
      const info = a.info as StreamPluginInfo | null;
      setMockStreamPlugin(info, String(a.script ?? ""));
      return null;
    }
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
      if (a.id === bundled.id) setMockStreamPlugin(a.enabled ? bundled : null, EMPTY_STREAMS);
      plugins = plugins.map((p) => (p.id === a.id ? { ...p, enabled: Boolean(a.enabled), status: a.enabled ? "running" : "disabled" } : p));
      return plugins.find((p) => p.id === a.id);
    }
    case "remove_plugin":
      if (a.id === bundled.id) setMockStreamPlugin(null);
      plugins = plugins.filter((p) => p.id !== a.id);
      return null;
  }
  return undefined;
}
