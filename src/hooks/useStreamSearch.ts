import { useEffect, useState } from "react";
import { catalogPage } from "@/services/catalogSearch";
import { DEFAULT_ADDON_URL, fetchAddonManifest, pickCatalog, storedAddonUrl, type AddonManifest, type CatalogMeta, type CatalogResponse } from "@/services/openStreams";
import { activateStreamPlugin, deactivateStreamPlugin, loadStreamPlugin } from "@/services/streamPlugin";

interface StreamSearch {
  q: string;
  provider: string;
  movie: CatalogMeta[];
  series: CatalogMeta[];
  pending: number;
  failed: boolean;
}

const initial = (q: string): StreamSearch => ({ q, provider: "", movie: [], series: [], pending: q ? 1 : 0, failed: false });

// Streams already owns the active provider. Only the app-wide search
// needs to load a plugin and connect to its manifest independently.
export function useStreamSearch(q: string, connected?: { baseUrl: string; manifest: AddonManifest }) {
  const [results, setResults] = useState(() => initial(q));
  const [attempt, retry] = useState(0);
  const [address, setBase] = useState<string>();
  const enabled = !!q && !connected;
  const base = connected?.baseUrl ?? address;
  const activeManifest = connected?.manifest;
  const catalogAttempt = connected ? attempt : 0;
  useEffect(() => {
    if (!enabled) return;
    let live = true;
    let activated = false;
    setBase(undefined);
    void loadStreamPlugin().then((plugin) => {
      if (!live) return;
      activated = !!plugin;
      setBase(plugin ? activateStreamPlugin(plugin) : storedAddonUrl());
    }).catch(() => { if (live) setBase(""); });
    return () => {
      live = false;
      if (activated) deactivateStreamPlugin();
    };
  }, [enabled, attempt]);

  useEffect(() => {
    if (!q || base === undefined) return;
    const controller = new AbortController();
    const { signal } = controller;
    setResults(initial(q));
    void (async () => {
      if (!base) throw new Error();
      const manifest = activeManifest ?? await fetchAddonManifest(base, signal);
      if (signal.aborted) return;
      setResults({ ...initial(q), provider: manifest.id, pending: 2 });
      for (const kind of ["movie", "series"] as const) {
        const catalog = pickCatalog(manifest, kind);
        const show = (page: CatalogResponse) => {
          if (!signal.aborted) setResults((s) => ({ ...s, [kind]: page.metas.filter((m) => m.type === kind) }));
        };
        const finish = (failed: boolean) => {
          if (!signal.aborted) setResults((s) => ({ ...s, pending: s.pending - 1, failed: s.failed || failed }));
        };
        if (!catalog || catalog.id.startsWith("custom-")) { finish(false); continue; }
        void catalogPage(base, manifest, catalog, { search: q, skip: 0 }, signal, show)
          .then((page) => { show(page); finish(false); }, () => finish(true));
      }
    })().catch(() => {
      // The default loopback add-on is optional. Its absence is normal.
      if (!signal.aborted) setResults({ ...initial(q), pending: 0, failed: base !== DEFAULT_ADDON_URL });
    });
    return () => controller.abort();
  }, [base, q, activeManifest, catalogAttempt]);

  return { ...(results.q === q ? results : initial(q)), retry: () => retry((n) => n + 1) };
}
