// "Find subtitles": asks the installed subtitle plugins for subtitles to
// what is playing and loads the one picked into the player.

import { useEffect, useState } from "react";
import { Download, LoaderCircle, Search } from "lucide-react";
import { Dialog } from "./Dialog";
import { Button, TextInput } from "./ui";
import { backend } from "@/services/backend";
import { toast } from "@/stores/toasts";
import type { PluginSubtitle, SubtitleQuery } from "@/types/api";
import { t } from "@/i18n";

export function FindSubtitlesDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const [query, setQuery] = useState<SubtitleQuery | null>(null);
  const [title, setTitle] = useState("");
  const [results, setResults] = useState<PluginSubtitle[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [searching, setSearching] = useState(false);
  const [loading, setLoading] = useState<string | null>(null);

  const search = async (q: SubtitleQuery) => {
    setSearching(true);
    setError(null);
    try {
      setResults(await backend.searchPluginSubtitles(q));
    } catch (e) {
      setResults(null);
      setError((e as Error).message);
    } finally {
      setSearching(false);
    }
  };

  useEffect(() => {
    if (!open) return;
    setResults(null);
    setError(null);
    let live = true;
    backend
      .subtitleQuery()
      .then((q) => {
        if (!live) return;
        setQuery(q);
        setTitle(q.title);
        void search(q);
      })
      .catch((e: Error) => live && setError(e.message));
    return () => {
      live = false;
    };
  }, [open]);

  const load = async (s: PluginSubtitle) => {
    setLoading(`${s.plugin}/${s.id}`);
    try {
      await backend.loadPluginSubtitle(s.plugin, s.id);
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
          if (query && title.trim()) void search({ ...query, title: title.trim() });
        }}
      >
        <TextInput aria-label={t("Title")} className="flex-1" value={title} onChange={(e) => setTitle(e.target.value)} />
        <Button type="submit" icon={searching ? LoaderCircle : Search} disabled={!query || searching}>{t("Search")}</Button>
      </form>
      {query && (
        <p className="mb-4 text-xs text-muted">
          {[query.year, query.fileName].filter(Boolean).join(" · ")}
          {episode}
          {query.languages.length > 0 && ` · ${t("Preferred languages: {list}", { list: query.languages.join(", ") })}`}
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
                <span className="w-10 shrink-0 text-xs font-semibold uppercase text-accent">{s.language || "?"}</span>
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-sm">{s.name}</span>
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
