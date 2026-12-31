import type { PluginSubtitle, PluginView, SubtitleQuery } from "@/types/api";
import { languageKey, uniqueLanguages, withoutLanguagePrefix } from "@/lib/languages";
import { backend } from "./backend";
import { loadStreamPlugin } from "./streamPlugin";
import { episodeRank } from "./sourceOrder";
import { matchesRelease, streamSuggestions, subtitleTitle } from "./subtitleMatch";

export type Provider = Pick<PluginView, "id" | "kind" | "name">;
export type Hit = PluginSubtitle & { url?: string };

export function subtitleProviders(plugins: PluginView[], ids: string[] | null) {
  return plugins.filter(p => p.enabled && p.status === "running" &&
    (p.kind === "stream-provider" || p.kind === "subtitle-provider") && (ids == null || ids.includes(p.id)));
}

function nameFor(label: string, language: string, provider: string) {
  return withoutLanguagePrefix(subtitleTitle(label), language) || provider;
}

async function fromProvider(provider: Provider, q: SubtitleQuery): Promise<Hit[]> {
  const { id, name } = provider;
  if (provider.kind === "subtitle-provider") {
    const subtitles = await backend.searchPluginSubtitles(id, q);
    return subtitles.filter(s => s.plugin === id).slice(0, 100).map(s => ({
      ...s, name: nameFor(s.name, s.language, name), pluginName: name,
    }));
  }
  const plugin = await loadStreamPlugin(id);
  if (!plugin || plugin.info.id !== id) throw new Error("Provider no longer running");
  if (!plugin.api.subtitles) return [];
  const data = await streamSuggestions(plugin.api.subtitles.bind(plugin.api), q) as { subtitles?: unknown } | null;
  if (!Array.isArray(data?.subtitles)) return [];
  const hits: Hit[] = [];
  for (const sub of data.subtitles.slice(0, 500)) {
    if (!sub || typeof sub.id !== "string" || !sub.id || sub.id.length > 1024 || typeof sub.url !== "string"
      || sub.url.length > 8192 || !/^https?:\/\//i.test(sub.url)) continue;
    const language = typeof sub.lang === "string" && /^[a-z-]{2,20}$/i.test(sub.lang) ? sub.lang : "";
    const label = typeof sub.label === "string" ? sub.label : "";
    const path = sub.url.split(/[?#]/)[0].toLowerCase();
    hits.push({
      plugin: id, pluginName: name, id: sub.id, language, url: sub.url,
      name: nameFor(label, language, name), hearingImpaired: /\b(sdh|hi|cc)\b/i.test(label),
      format: path.endsWith(".vtt") ? "vtt" : /\.ass$|\.ssa$/.test(path) ? "ass" : "srt",
    });
    if (hits.length === 100) break;
  }
  return hits;
}

export const hitKey = (s: Hit) => JSON.stringify([s.plugin, s.id]);

export function rankSubtitles(query: SubtitleQuery, hits: Hit[]) {
  const wanted = uniqueLanguages(query.languages).map(languageKey);
  const episode = query.season != null && query.episode != null ? { season: query.season, episode: query.episode } : null;
  const seen = new Set<string>();
  const urls = new Set<string>();
  const ranked = [];
  for (const s of hits) {
    const key = hitKey(s);
    const match = episodeRank({ filename: s.name }, episode);
    if (match < 0 || seen.has(key) || (s.url && urls.has(s.url))) continue;
    seen.add(key);
    if (s.url) urls.add(s.url);
    const index = wanted.indexOf(languageKey(s.language));
    ranked.push({ s, order: index < 0 ? wanted.length : index, match, exact: Number(matchesRelease(query.fileName, s.name)) });
  }
  return ranked.sort((a,b) => a.order - b.order || b.exact - a.exact || b.match - a.match).map(r => r.s);
}

/** Publish partial results immediately. A hung plugin cannot occupy the
 * entire pool, and closing or replacing a search discards late answers. */
export async function searchProviders(providers: Provider[], q: SubtitleQuery, signal: AbortSignal,
  publish: (hits: Hit[], failures: string[]) => void) {
  const replies: Hit[][] = [];
  const failures: string[] = [];
  let next = 0;
  async function worker() {
    while (!signal.aborted && next < providers.length) {
      const index = next++;
      const provider = providers[index]!;
      let timeout: ReturnType<typeof setTimeout> | undefined;
      let cancel!: () => void;
      try {
        const deadline = new Promise<never>((_, reject) => {
          cancel = () => reject(new Error("Search ended"));
          signal.addEventListener("abort", cancel, { once: true });
          timeout = setTimeout(cancel, 20_000);
        });
        replies[index] = await Promise.race([fromProvider(provider, q), deadline]);
      } catch {
        failures.push(provider.name);
      } finally {
        clearTimeout(timeout);
        signal.removeEventListener("abort", cancel);
      }
      if (!signal.aborted) publish(rankSubtitles(q, replies.flat()), failures.slice());
    }
  }
  await Promise.all(Array.from({ length: Math.min(3, providers.length) }, worker));
}
