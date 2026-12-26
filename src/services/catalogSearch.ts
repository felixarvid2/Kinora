import { fetchAddonCatalog, PLUGIN_ADDON_URL, type AddonCatalog, type AddonManifest, type CatalogResponse } from "./openStreams";

// Only public catalogue pages, never sources, personal URLs or custom pages.
const pages = new Map<string, { expires: number; page: CatalogResponse }>();

export async function catalogPage(
  base: string, manifest: AddonManifest, catalog: AddonCatalog,
  options: { search: string; skip: number; genre?: string },
  signal: AbortSignal, preview: (page: CatalogResponse) => void,
): Promise<CatalogResponse> {
  const { search, skip, genre } = options;
  if (base !== PLUGIN_ADDON_URL || manifest.id !== "org.kinora.open-streams" || catalog.id.startsWith("custom-")) {
    return fetchAddonCatalog(base, catalog, options, signal);
  }
  const key = JSON.stringify([manifest.version, catalog.type, catalog.id, search.trim(), skip, genre || ""]);
  const cached = pages.get(key);
  if (cached && cached.expires > Date.now()) return cached.page;
  // The combined catalogue waits for the Archive whenever Cinemeta
  // returns fewer than 24 hits. Show that first batch as soon as it arrives.
  const fast = !!search && !skip && !genre && catalog.id.endsWith("-popular")
    && manifest.catalogs.find((c) => c.type === catalog.type && c.id === (catalog.type === "series" ? "cinema-series" : "cinema-movies"));
  let complete = false;
  if (fast) {
    void fetchAddonCatalog(base, fast, options, signal).then((page) => {
      if (!complete && !signal.aborted && page.metas.length) preview(page);
    }).catch(() => { /* The full catalogue handles fallback and errors. */ });
  }
  try {
    const page = await fetchAddonCatalog(base, catalog, options, signal);
    if (!signal.aborted && page.metas.length) {
      if (pages.size >= 32) pages.delete(pages.keys().next().value!);
      pages.set(key, { page, expires: Date.now() + 120_000 });
    }
    return page;
  } finally { complete = true; }
}
