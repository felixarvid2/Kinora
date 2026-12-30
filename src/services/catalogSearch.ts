import { MetadataCache } from "./metadataCache";
import { fetchAddonCatalog, PLUGIN_ADDON_URL, type AddonCatalog, type AddonManifest, type CatalogResponse } from "./openStreams";

// Only public catalogue pages, never sources, personal URLs or custom pages.
const pages = new MetadataCache<CatalogResponse>(32, 2 * 1024 * 1024, 120_000);

export async function catalogPage(
  base: string, manifest: AddonManifest, catalog: AddonCatalog,
  options: { search: string; skip: number; genre?: string },
  signal: AbortSignal, preview: (page: CatalogResponse) => void,
): Promise<CatalogResponse> {
  signal.throwIfAborted();
  const { search, skip, genre } = options;
  if (base !== PLUGIN_ADDON_URL || manifest.id !== "org.kinora.open-streams" || catalog.id.startsWith("custom-")) {
    return fetchAddonCatalog(base, catalog, options, signal);
  }
  const key = JSON.stringify([manifest.version, catalog.type, catalog.id, search.trim(), skip, genre || ""]);
  const cached = pages.get(key);
  if (cached) return cached;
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
      pages.put(key, page, JSON.stringify(page).length);
    }
    return page;
  } finally { complete = true; }
}
