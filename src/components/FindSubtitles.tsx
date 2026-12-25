// "Find subtitles": asks the installed subtitle plugins for subtitles to
// what is playing and loads the one picked into the player.

import { useEffect, useRef, useState } from "react";
import { Download, LoaderCircle, Search } from "lucide-react";
import { Dialog } from "./Dialog";
import { Button, TextInput } from "./ui";
import { usePlayer } from "@/stores/player";
import { matchesRelease, streamSuggestions, subtitleContext } from "@/services/subtitleMatch";
import { backend } from "@/services/backend";
import { loadStreamPlugin, type LoadedStreamPlugin } from "@/services/streamPlugin";
import { toast } from "@/stores/toasts";
import type { PluginSubtitle, StreamSubtitleObject, SubtitleQuery } from "@/types/api";
import { t } from "@/i18n";
import { languageName, uniqueLanguages, withoutLanguagePrefix } from "@/lib/languages";

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** Read the subtitle objects an Open Streams plugin found. */
function parseStreamSubtitles(raw: unknown): StreamSubtitleObject[] {
  if (!isRecord(raw) || !Array.isArray(raw.subtitles)) return [];
  const out: StreamSubtitleObject[] = [];
  for (const item of raw.subtitles) {
    if (!isRecord(item)) continue;
    const id = typeof item.id === "string" ? item.id : "";
    const url = typeof item.url === "string" ? item.url : "";
    const lang = typeof item.lang === "string" ? item.lang : "";
    if (!id || !/^https?:\/\//i.test(url)) continue;
    out.push({ id, url, lang, ...(typeof item.label === "string" && item.label ? { label: item.label } : {}) });
    if (out.length >= 100) break;
  }
  return out;
}

function subtitleFormat(url: string): "srt" | "vtt" | "ass" {
  const path = url.split(/[?#]/)[0]!.toLowerCase();
  if (path.endsWith(".vtt")) return "vtt";
  if (path.endsWith(".ass") || path.endsWith(".ssa")) return "ass";
  return "srt";
}

export function FindSubtitlesDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const [query, setQuery] = useState<SubtitleQuery | null>(null);
  const [title, setTitle] = useState("");
  const [results, setResults] = useState<PluginSubtitle[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [searching, setSearching] = useState(false);
  const [loading, setLoading] = useState<string | null>(null);
  const [streamPlugin, setStreamPlugin] = useState<LoadedStreamPlugin | null>(null);
  const streamUrls = useRef(new Map<string, StreamSubtitleObject>());

  const search = async (q: SubtitleQuery, plugin: LoadedStreamPlugin | null) => {
    setSearching(true);
    setError(null);
    streamUrls.current.clear();
    let streamResults: PluginSubtitle[] = [];
    let streamOk = false;
    let streamError: string | null = null;
    if (plugin?.api.subtitles) {
      try {
        const raw = await streamSuggestions(plugin.api.subtitles.bind(plugin.api), q);
        streamOk = true;
        streamResults = parseStreamSubtitles(raw).map((sub) => {
          const key = `${plugin.info.id}/${sub.id}`;
          streamUrls.current.set(key, sub);
          return {
            plugin: plugin.info.id,
            pluginName: plugin.info.name,
            id: sub.id,
            language: sub.lang,
            name: withoutLanguagePrefix(sub.label ?? "", sub.lang) || plugin.info.name,
            format: subtitleFormat(sub.url),
            hearingImpaired: /\b(sdh|hi)\b/i.test(sub.label ?? ""),
          };
        });
      } catch (e) {
        streamError = (e as Error).message;
      }
    }
    let pluginResults: PluginSubtitle[] = [];
    let pluginError: string | null = null;
    try {
      pluginResults = (await backend.searchPluginSubtitles(q)).map((sub) => ({
        ...sub, name: withoutLanguagePrefix(sub.name, sub.language) || sub.pluginName,
      }));
    } catch (e) {
      pluginError = (e as Error).message;
    }
    const merged = [...streamResults, ...pluginResults].sort((a, b) =>
      Number(matchesRelease(q.fileName, b.name)) - Number(matchesRelease(q.fileName, a.name))
    );
    setResults(merged);
    if (merged.length === 0) {
      setError(streamOk ? null : (streamError ?? pluginError));
    } else {
      setError(null);
    }
    setSearching(false);
  };

  useEffect(() => {
    if (!open) return;
    setResults(null);
    setError(null);
    let live = true;
    Promise.all([backend.subtitleQuery(), loadStreamPlugin().catch(() => null)])
      .then(([q, plugin]) => {
        if (!live) return;
        const queue = usePlayer.getState().queue;
        q = subtitleContext(q, queue?.current != null ? queue.entries[queue.current]?.location : undefined);
        setQuery(q);
        setTitle(q.title);
        setStreamPlugin(plugin);
        void search(q, plugin);
      })
      .catch((e: Error) => live && setError(e.message));
    return () => {
      live = false;
    };
  }, [open]);

  const load = async (s: PluginSubtitle) => {
    setLoading(`${s.plugin}/${s.id}`);
    try {
      const stream = streamUrls.current.get(`${s.plugin}/${s.id}`);
      if (stream) {
        await backend.loadStreamSubtitle({
          plugin: s.plugin,
          url: stream.url,
          language: stream.lang,
          name: s.name,
        });
      } else {
        await backend.loadPluginSubtitle(s.plugin, s.id);
      }
      toast.success(t("Loaded subtitles: {name}", { name: s.name }));
      onClose();
    } catch (e) {
      toast.error((e as Error).message);
    } finally {
      setLoading(null);
    }
  };

  const episode = query?.season != null && query.episode != null ? ` · S${String(query.season).padStart(2, "0")}E${String(query.episode).padStart(2, "0")}` : "";
  return (
    <Dialog open={open} title={t("Find subtitles")} onClose={onClose}>
      <form
        className="mb-2 flex gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          if (query && title.trim()) void search(title.trim() === query.title ? query : {
            title: title.trim(), year: query.year, season: query.season, episode: query.episode,
            languages: query.languages, fileName: null,
          }, streamPlugin);
        }}
      >
        <TextInput aria-label={t("Title")} className="flex-1" value={title} onChange={(e) => setTitle(e.target.value)} />
        <Button type="submit" icon={searching ? LoaderCircle : Search} disabled={!query || searching}>{t("Search")}</Button>
      </form>
      {query && (
        <p className="mb-4 break-all text-xs text-muted">
          {[query.year, query.fileName].filter(Boolean).join(" · ")}
          {episode}
          {query.languages.length > 0 && ` · ${t("Preferred languages: {list}", { list: uniqueLanguages(query.languages).map(languageName).join(", ") })}`}
        </p>
      )}
      {error && <p role="alert" className="text-sm text-danger">{error}</p>}
      {results && results.length === 0 && <p className="text-sm text-muted">{t("No subtitles found.")}</p>}
      {results && results.length > 0 && (
        <ul aria-label={t("Subtitles found")} className="divide-y divide-line overflow-hidden rounded-xl border border-line">
          {results.map((s) => {
            const key = `${s.plugin}/${s.id}`;
            return (
              <li key={key} className="flex items-center gap-3 px-4 py-2.5">
                <span className="min-w-0 flex-1">
                  <span className="block text-xs font-semibold text-accent">{languageName(s.language)}</span>
                  <span className="block truncate text-sm">{matchesRelease(query?.fileName ?? null, s.name) && <span className="text-accent">✓ </span>}{s.name}</span>
                  <span className="block text-xs text-muted">
                    {[s.pluginName, s.format.toUpperCase(), s.hearingImpaired ? t("For the hard of hearing") : null].filter(Boolean).join(" · ")}
                  </span>
                </span>
                <Button icon={loading === key ? LoaderCircle : Download} disabled={loading !== null} onClick={() => void load(s)} aria-label={t("Load {name}", { name: s.name })}>
                  {t("Load")}
                </Button>
              </li>
            );
          })}
        </ul>
      )}
    </Dialog>
  );
}
