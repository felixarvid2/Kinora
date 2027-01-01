import { useEffect, useState } from "react";
import { useNavigate, useSearchParams } from "react-router";
import { Search as SearchIcon } from "lucide-react";
import { Button, EmptyState, ErrorState, PageHeader, Section } from "@/components/ui";
import { StreamSearchResults } from "@/components/StreamSearchResults";
import { useStreamSearch } from "@/hooks/useStreamSearch";
import { combineLibrary, libraryStreams } from "@/services/streamLibrary";
import { streamLocation } from "@/services/streamResume";
import { StreamTitles } from "@/components/StreamTitles";
import { SavedStreams } from "@/components/SavedStreams";
import { useLoad } from "@/hooks/useLoad";
import { MediaGrid } from "@/components/Media";
import { backend } from "@/services/backend";
import type { ItemKind, ItemSummary } from "@/types/api";
import { usePlayItem } from "@/hooks/usePlayItem";
import { useScans } from "@/stores/scans";
import { toast } from "@/stores/toasts";
import { msg, t, tn } from "@/i18n";

/** Results shown per group at first; "Show more" adds another page. */
const PER_KIND = 24;

const GROUPS: { title: string; kinds: ItemKind[] }[] = [
  { title: msg("Movies"), kinds: ["movie", "video"] },
  { title: msg("TV shows"), kinds: ["show"] },
  { title: msg("Episodes"), kinds: ["episode"] },
  { title: msg("Artists"), kinds: ["artist"] },
  { title: msg("Albums"), kinds: ["album"] },
  { title: msg("Tracks"), kinds: ["track"] },
];

interface Results {
  q: string;
  items: ItemSummary[];
  counts: Partial<Record<ItemKind, number>>;
  /** Pages of "Show more" loaded for each group. */
  pages: Record<string, number>;
}

function countsByKind(counts: { kind: ItemKind; total: number }[]): Partial<Record<ItemKind, number>> {
  const out: Partial<Record<ItemKind, number>> = {};
  for (const c of counts) out[c.kind] = c.total;
  return out;
}

export function SearchPage() {
  const [params] = useSearchParams();
  const q = (params.get("q") ?? "").trim();
  const navigate = useNavigate();
  const streams = useStreamSearch(q);
  const [results, setResults] = useState<Results | null>(null);
  const [failed, setFailed] = useState<{ q: string; error: Error } | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [loadingMore, setLoadingMore] = useState<string | null>(null);
  const revision = useScans((s) => s.revision);
  const play = usePlayItem();
  useEffect(() => {
    if (!q) return;
    let stale = false;
    // The first page holds the best PER_KIND of every kind; the counts
    // say how many match in all.
    void backend
      .searchPage({ text: q, limit: PER_KIND })
      .then((r) => {
        if (stale) return;
        setFailed(null);
        setResults({ q, items: r.items, counts: countsByKind(r.counts), pages: {} });
      })
      .catch((error: Error) => !stale && setFailed({ q, error }));
    return () => {
      stale = true;
    };
  }, [q, revision, attempt]);

  // The next page of one group. All of the group's kinds hold the same
  // number of pages, so their page number gives the offset for each of them.
  async function loadMore(title: string, kinds: ItemKind[], pages: number) {
    setLoadingMore(title);
    try {
      const r = await backend.searchPage({ text: q, kinds, limit: PER_KIND, offset: (pages + 1) * PER_KIND });
      setResults((prev) =>
        prev?.q === q
          ? {
              ...prev,
              items: [...prev.items, ...r.items],
              counts: { ...prev.counts, ...countsByKind(r.counts) },
              pages: { ...prev.pages, [title]: pages + 1 },
            }
          : prev,
      );
    } catch (e) {
      toast.error((e as Error).message);
    } finally {
      setLoadingMore(null);
    }
  }

  const saved = useLoad(() => backend.savedStreams(), []);
  const titles = useLoad(async () => libraryStreams(await backend.streamTitles(), await backend.streamActivity(), null), []);
  const linked = q ? (titles.data ?? []).filter((s) => s.title.toLocaleLowerCase().includes(q.toLocaleLowerCase())) : [];
  const matches = q ? (saved.data ?? []).filter((s) => s.title.toLocaleLowerCase().includes(q.toLocaleLowerCase())) : [];
  const existing = new Set([...linked, ...matches].map((item) => item.location));
  const unseen = (items: typeof streams.movie) => items.filter((m) => !existing.has(streamLocation(streams.provider, m, null)));

  const current = results?.q === q ? results : null;
  const local = current?.items ?? [];
  const movie = unseen(streams.movie);
  const series = unseen(streams.series);
  const candidates = [...movie, ...series].map((m) => ({
    automatic: true, location: streamLocation(streams.provider, m, null), title: m.name, poster: m.poster ?? null,
    year: Number(m.releaseInfo?.match(/\d{4}/)?.[0]) || null,
  }));
  const combined = combineLibrary(local, [...linked, ...candidates]);
  const cards = combined.linked.filter((s,i) => i < linked.length || s.localId);
  const mergedLinks = new Set(cards.map((s) => s.location));
  const distinct = (m: typeof movie[number]) => !mergedLinks.has(streamLocation(streams.provider, m, null));
  const remote = { ...streams, movie: movie.filter(distinct), series: series.filter(distinct) };
  const items = combined.items;
  const counts = current?.counts ?? {};
  const total = cards.length - combined.merged.size + matches.length + Object.values(counts).reduce((a, b) => a + (b ?? 0), 0);
  // Groups in the order of their best result, so the closest match is on top.
  const groups = GROUPS.map((g) => ({
    ...g,
    items: items.filter((i) => g.kinds.includes(i.kind)),
    count: g.kinds.reduce((n, k) => n + (counts[k] ?? 0), 0) - local.filter((i) => combined.merged.has(i.id) && g.kinds.includes(i.kind)).length,
    page: current?.pages[g.title] ?? 0,
  }))
    .filter((g) => g.items.length || g.count > 0)
    .sort((a, b) => items.indexOf(a.items[0]!) - items.indexOf(b.items[0]!));
  return (
    <>
      <PageHeader
        actions={<Button onClick={() => navigate("/discover?q=" + encodeURIComponent(q))}>{t("Find something to watch")}</Button>}
        title={q ? t("Results for “{q}”", { q }) : t("Search")}
        subtitle={current ? tn(total, "{n} match across your libraries", "{n} matches across your libraries") : undefined}
      />
      {!q && (
        <EmptyState icon={SearchIcon} title={t("Search your libraries")}>
          {t("Type in the search box at the top of the sidebar.")}{" "}
          {t("Press {slash} or {ctrlK} to jump there from anywhere.")
            .split(/(\{\w+\})/)
            .map((part, i) =>
              part === "{slash}" || part === "{ctrlK}" ? (
                <kbd key={i} className="rounded bg-surface-2 px-1.5 py-0.5 text-xs">{part === "{slash}" ? "/" : "Ctrl K"}</kbd>
              ) : (
                part
              ),
            )}
        </EmptyState>
      )}
      {q && failed?.q === q && <ErrorState error={failed.error} onRetry={() => setAttempt((n) => n + 1)} />}
      {q && saved.error && <ErrorState error={saved.error} onRetry={saved.reload} />}
      {q && titles.error && <ErrorState error={titles.error} onRetry={titles.reload} />}
      <StreamTitles items={cards} />
      <SavedStreams items={matches} reload={saved.reload} />
      <StreamSearchResults key={q} results={remote} onOpen={(item) => {
        const streamTitle = { title: item.name, location: streamLocation(streams.provider, item, null),
          year: Number(item.releaseInfo?.match(/\d{4}/)?.[0]) || null, poster: item.poster ?? null };
        navigate("/streams", { state: { streamTitle } });
      }} />
      {q && !streams.pending && !streams.failed && !remote.movie.length && !remote.series.length && current && titles.data && !cards.length && saved.data && !matches.length && items.length === 0 && (
        <EmptyState icon={SearchIcon} title={t("Nothing found")}>
          {t("No results for “{q}”. Try a shorter title or check the spelling.", { q })}
        </EmptyState>
      )}
      {groups.map((g) => (
        <Section
          key={g.title}
          title={t(g.title)}
          action={
            g.count > g.items.length ? (
              <Button
                variant="ghost"
                disabled={loadingMore === g.title}
                onClick={() => void loadMore(g.title, g.kinds, g.page)}
              >
                {loadingMore === g.title ? t("Loading…") : t("Show more")}
              </Button>
            ) : undefined
          }
        >
          <MediaGrid items={g.items} onPlay={(i) => void play(i)} />
        </Section>
      ))}
    </>
  );
}
