import { sameAudioLanguage } from "./episodeAudio";
import { backend } from "./backend";
import { catalogPage } from "./catalogSearch";
import {
  parseCatalogMetas, pickCatalog,
  type AddonCatalog, type AddonManifest, type CatalogMeta, type CatalogResponse,
} from "./openStreams";

export type BrowseKind = "movie" | "series" | "all" | "anime" | "kids";
export type KidsAudio = "sv" | "en";
export type BrowseSort = "popular" | "newest";

export interface BrowseSource {
  catalog: AddonCatalog;
  genre?: string;
  cinemetaAnime?: boolean;
  animeOnly?: boolean;
}

export function browseSources(manifest: AddonManifest, pluginId: string | undefined, kind: BrowseKind, sort: BrowseSort): BrowseSource[] {
  const sources: BrowseSource[] = [];
  for (const type of ["movie", "series"] as const) {
    if (kind === "kids") {
      const available = manifest.catalogs.filter(c => c.type === type && !c.id.startsWith("custom-"));
      const dedicated = available.find(c => /\b(kids|children|barn|familj|family)\b/i.test(c.id + " " + c.name));
      if (dedicated) {
        sources.push({ catalog: dedicated });
      } else {
        for (const catalog of available) {
          const genre = catalog.extra?.find(e => e.name === "genre")?.options
            ?.find(g => /^(kids|children|barn|familj|family)$/i.test(g));
          if (genre) {
            sources.push({ catalog, genre });
            break;
          }
        }
      }
      continue;
    }
    if (kind !== "all" && kind !== "anime" && kind !== type) continue;
    const catalog = pickCatalog(manifest, type, sort);
    if (!catalog || catalog.id.startsWith("custom-")) continue;
    if (kind !== "anime") {
      sources.push({ catalog });
      continue;
    }
    const available = manifest.catalogs.filter((c) => c.type === type && !c.id.startsWith("custom-"));
    const dedicated = available.find((c) => /\banime\b/i.test(c.id + " " + c.name));
    if (dedicated) {
      sources.push({ catalog: dedicated });
      continue;
    }
    const filtered = available.find(animeGenre);
    if (filtered) sources.push({ catalog: filtered, genre: animeGenre(filtered) });
    else if (pluginId === "org.kinora.open-streams" && manifest.id === pluginId) {
      // The bundled plugin filters on the displayed genres, where Cinemeta
      // labels many anime titles "Animation" even in its dedicated Anime feed.
      sources.push({ catalog, cinemetaAnime: true });
    }
  }
  if (kind === "all") {
    // Keep the main catalogs first. An anime-only provider may already
    // have supplied its dedicated catalog as the default for this type.
    for (const source of browseSources(manifest, pluginId, "anime", "popular")) {
      if (!source.genre && !source.cinemetaAnime && sources.some((s) => s.catalog === source.catalog)) continue;
      sources.push({ ...source, animeOnly: true });
    }
  }
  return sources;
}

function animeGenre(catalog: AddonCatalog) {
  return catalog.extra?.find((e) => e.name === "genre")?.options?.find((g) => /^anime$/i.test(g));
}

export async function browsePage(
  base: string, manifest: AddonManifest, source: BrowseSource,
  options: { search: string; skip: number; genre: string },
  signal: AbortSignal, preview: (page: CatalogResponse) => void,
) {
  const { catalog } = source;
  if (!source.cinemetaAnime) {
    const page = await catalogPage(base, manifest, catalog, { ...options, genre: source.genre ?? options.genre }, signal, preview);
    return { metas: page.metas, next: page.metas.length >= 24 ? options.skip + page.metas.length : null };
  }

  const offset = options.skip ? "&skip=" + options.skip : "";
  const url = `https://v3-cinemeta.strem.io/catalog/${catalog.type}/top/genre=Anime${offset}.json`;
  const response = await backend.streamPluginFetch(manifest.id, { url, headers: {} });
  signal.throwIfAborted();
  if (response.status !== 200) throw new Error(`Cinemeta HTTP ${response.status}`);
  const raw = JSON.parse(response.body);
  if (!Array.isArray(raw?.metas)) throw new Error("Invalid Cinemeta catalog");
  const metas = parseCatalogMetas(raw.metas, catalog.type)
    .filter((m) => m.type === catalog.type && /^tt\d{5,10}$/.test(m.id));
  return { metas, next: raw.metas.length >= 50 ? options.skip + raw.metas.length : null };
}

// Preserve the provider order inside each group. Unknown audio is common
// in Family feeds, so keep those titles ahead of known language mismatches.
export function kidsByAudio(titles: CatalogMeta[], wanted: KidsAudio) {
  function rank(m: CatalogMeta) {
    if (!m.audioLanguages?.length) return 1;
    return m.audioLanguages.some(lang => sameAudioLanguage(lang, wanted)) ? 0 : 2;
  }
  return [...titles].sort((a, b) => rank(a) - rank(b));
}

// Interleave independent popularity rankings. IDs may be reused across types.
export function mergeTitles(pages: CatalogMeta[][], sort: BrowseSort, previous: CatalogMeta[] = []) {
  const key = (m: CatalogMeta) => m.type + "/" + m.id;
  const seen = new Set(previous.map(key));
  const titles: CatalogMeta[] = [];
  const count = Math.max(...pages.map((p) => p.length));
  for (let i = 0; i < count; i++) {
    for (const page of pages) {
      const title = page[i];
      if (!title || seen.has(key(title))) continue;
      seen.add(key(title));
      titles.push(title);
    }
  }
  if (sort === "newest" && pages.length > 1) {
    const year = (title: CatalogMeta) => Number(title.releaseInfo?.match(/\d{4}/)?.[0] ?? 0);
    titles.sort((a, b) => year(b) - year(a));
  }
  return previous.concat(titles);
}
