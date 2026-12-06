import { useEffect, useState } from "react";
import { useSearchParams } from "react-router";
import { Search as SearchIcon } from "lucide-react";
import { EmptyState, PageHeader, Section } from "@/components/ui";
import { MediaGrid } from "@/components/Media";
import { backend } from "@/services/backend";
import type { ItemKind, ItemSummary } from "@/types/api";
import { usePlayItem } from "@/hooks/usePlayItem";
import { useScans } from "@/stores/scans";
import { msg, t, tn } from "@/i18n";

/** Results shown per group; the counts say how many there are in all. */
const PER_KIND = 24;

const GROUPS: { title: string; kinds: ItemKind[] }[] = [
  { title: msg("Movies"), kinds: ["movie", "video"] },
  { title: msg("TV shows"), kinds: ["show"] },
  { title: msg("Episodes"), kinds: ["episode"] },
  { title: msg("Artists"), kinds: ["artist"] },
  { title: msg("Albums"), kinds: ["album"] },
  { title: msg("Tracks"), kinds: ["track"] },
];

export function SearchPage() {
  const [params] = useSearchParams();
  const q = (params.get("q") ?? "").trim();
  const [results, setResults] = useState<{ q: string; items: ItemSummary[]; counts: number[] } | null>(null);
  const revision = useScans((s) => s.revision);
  const play = usePlayItem();
  useEffect(() => {
    if (!q) return;
    let stale = false;
    // Each group shows its best PER_KIND; the counts use the same text match.
    void Promise.all([backend.search(q, PER_KIND), Promise.all(GROUPS.map((g) => backend.countItems({ search: q, kinds: g.kinds })))])
      .then(([items, counts]) => !stale && setResults({ q, items, counts }))
      .catch(() => !stale && setResults({ q, items: [], counts: [] }));
    return () => {
      stale = true;
    };
  }, [q, revision]);

  const items = results?.q === q ? results.items : null;
  // Groups in the order of their best result, so the closest match is on top.
  const counts = results?.q === q ? results.counts : [];
  const total = items ? Math.max(items.length, counts.reduce((a, b) => a + b, 0)) : 0;
  const groups = GROUPS.map((g, n) => ({ ...g, items: (items ?? []).filter((i) => g.kinds.includes(i.kind)), count: counts[n] ?? 0 }))
    .filter((g) => g.items.length)
    .sort((a, b) => (items ?? []).indexOf(a.items[0]!) - (items ?? []).indexOf(b.items[0]!));
  return (
    <>
      <PageHeader
        title={q ? t("Results for “{q}”", { q }) : t("Search")}
        subtitle={items ? tn(total, "{n} match across your libraries", "{n} matches across your libraries") : undefined}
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
      {q && items && items.length === 0 && (
        <EmptyState icon={SearchIcon} title={t("Nothing found")}>
          {t("No titles or descriptions match “{q}”. Search looks at every library, but not at files that are not in one.", { q })}
        </EmptyState>
      )}
      {groups.map((g) => (
        <Section key={g.title} title={t(g.title)}>
          <MediaGrid items={g.items} onPlay={(i) => void play(i)} />
          {g.count > g.items.length && (
            <p role="note" className="mt-4 text-sm text-muted">
              {t("The best {n} of {total}. Search inside a library to see them all.", { n: g.items.length, total: g.count })}
            </p>
          )}
        </Section>
      ))}
    </>
  );
}
