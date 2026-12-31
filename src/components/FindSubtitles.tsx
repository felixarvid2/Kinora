import { useCallback, useEffect, useRef, useState } from "react";
import { Download, LoaderCircle, Search } from "lucide-react";
import { Dialog } from "./Dialog";
import { Button, TextInput, Toggle } from "./ui";
import { rememberExternal, usePlayer } from "@/stores/player";
import { useSettings } from "@/stores/settings";
import { matchesRelease, subtitleContext, subtitleTitle } from "@/services/subtitleMatch";
import { type Hit, type Provider, hitKey, searchProviders, subtitleProviders } from "@/services/subtitleProviders";
import { backend } from "@/services/backend";
import { toast } from "@/stores/toasts";
import type { SubtitleQuery } from "@/types/api";
import { t } from "@/i18n";
import { languageName, uniqueLanguages } from "@/lib/languages";

export function FindSubtitlesDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const location = usePlayer(x => x.snapshot?.location ?? "");
  return (
    <Dialog open={open} title={t("Find subtitles")} onClose={onClose}>
      <SearchForm key={location} location={location} onClose={onClose} />
    </Dialog>
  );
}

function SearchForm({ location, onClose }: { location: string; onClose: () => void }) {
  const [query, setQuery] = useState<SubtitleQuery | null>(null);
  const [title, setTitle] = useState("");
  const [results, setResults] = useState<Hit[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [searching, setSearching] = useState(false);
  const [loading, setLoading] = useState<string | null>(null);
  const [providers, setProviders] = useState<Provider[]>([]);
  const [failures, setFailures] = useState<string[]>([]);
  const [second, setSecond] = useState(false);
  const canChoose = usePlayer(x => x.snapshot?.subtitleTrack != null);
  const selected = useSettings(x => x.settings?.subtitles.providers);
  const active = useRef<AbortController | null>(null);

  const run = useCallback((q: SubtitleQuery, chosen: Provider[]) => {
    active.current?.abort();
    const controller = new AbortController();
    active.current = controller;
    setResults(null);
    setFailures([]);
    setError(null);
    q = { ...q, title: subtitleTitle(q.title) };
    setSearching(false);
    if (!q.title || !chosen.length) return;
    setSearching(true);
    void searchProviders(chosen, q, controller.signal, (hits, errors) => {
      setResults(hits);
      setFailures(errors);
    }).finally(() => { if (!controller.signal.aborted) setSearching(false); });
  }, []);

  useEffect(() => {
    let live = true;
    Promise.all([backend.subtitleQuery(), backend.listPlugins(),
      selected === undefined ? backend.getSettings().then(s => s.subtitles.providers) : selected])
      .then(([base, plugins, ids]) => {
        if (!live) return;
        const q = subtitleContext(base, location);
        const chosen = subtitleProviders(plugins, ids);
        setQuery(q);
        setTitle(q.title);
        setProviders(chosen);
        run(q, chosen);
      })
      .catch(() => live && setError(t("Could not read the current title or providers.")));
    return () => {
      live = false;
      active.current?.abort();
    };
  }, [location, run, selected]);

  const load = async (s: Hit) => {
    const signal = active.current?.signal;
    const before = usePlayer.getState().snapshot;
    const target = { location, secondary: second && canChoose };
    setLoading(hitKey(s));
    try {
      if (s.url) {
        await backend.loadStreamSubtitle({ plugin: s.plugin, url: s.url, language: s.language, name: s.name, target });
      } else {
        await backend.loadPluginSubtitle(s.plugin, s.id, target);
      }
      if (signal?.aborted) return;
      if (before) void rememberExternal(before, target.secondary);
      toast.success(t("Loaded subtitles: {name}", { name: s.name }));
      onClose();
    } catch {
      if (!signal?.aborted) toast.error(t("Could not load subtitles from {provider}.", { provider: s.pluginName }));
    } finally {
      if (!signal?.aborted) setLoading(null);
    }
  };

  const episode = query?.season != null && query.episode != null ? " · S" + String(query.season).padStart(2, "0") + "E" + String(query.episode).padStart(2, "0") : "";
  return (
    <>
      <form
        className="mb-2 flex gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          if (query && title.trim()) run(title.trim() === query.title ? query : {
            title: title.trim(), year: query.year, season: query.season, episode: query.episode,
            languages: query.languages, fileName: null,
          }, providers);
        }}
      >
        <TextInput aria-label={t("Title")} className="flex-1" value={title} onChange={(e) => setTitle(e.target.value)} />
        <Button type="submit" icon={searching ? LoaderCircle : Search} disabled={!query || !providers.length || !!loading || !title.trim()}>{t("Search")}</Button>
      </form>
      {query && (
        <p className="mb-4 break-all text-xs text-muted">
          {[query.year, query.fileName].filter(Boolean).join(" · ")}
          {episode}
          {query.languages.length > 0 && ` · ${t("Preferred languages: {list}", { list: uniqueLanguages(query.languages).map(languageName).join(", ") })}`}
        </p>
      )}
      {error && <p role="alert" className="text-sm text-danger">{error}</p>}
      {failures.length > 0 && <p role="status" className="mb-2 text-sm text-muted">{t("No reply from {providers}", { providers: failures.join(", ") })}</p>}
      {query && !providers.length && <p className="text-sm text-muted">{t("Select a running provider in Settings → Subtitles to search online.")}</p>}
      {canChoose && <Toggle label={t("Load as second subtitle")} checked={second} onChange={setSecond} />}
      {!searching && results && results.length === 0 && <p className="text-sm text-muted">{t("No subtitles found.")}</p>}
      {results && results.length > 0 && (
        <ul aria-label={t("Subtitles found")} className="divide-y divide-line overflow-hidden rounded-xl border border-line">
          {results.map((s) => {
            const key = hitKey(s);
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
    </>
  );
}
