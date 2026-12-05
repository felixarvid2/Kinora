import { useEffect, useState } from "react";
import { useSearchParams } from "react-router";
import { Search as SearchIcon } from "lucide-react";
import { EmptyState, PageHeader, Section } from "@/components/ui";
import { MediaGrid } from "@/components/Media";
import { backend } from "@/services/backend";
import type { ItemKind, ItemSummary } from "@/types/api";
import { usePlayItem } from "@/hooks/usePlayItem";
import { useScans } from "@/stores/scans";

const GROUPS: { title: string; kinds: ItemKind[] }[] = [
  { title: "Movies", kinds: ["movie", "video"] },
  { title: "TV shows", kinds: ["show"] },
  { title: "Episodes", kinds: ["episode"] },
  { title: "Artists", kinds: ["artist"] },
  { title: "Albums", kinds: ["album"] },
  { title: "Tracks", kinds: ["track"] },
];

export function SearchPage() {
  const [params] = useSearchParams();
  const q = (params.get("q") ?? "").trim();
  const [results, setResults] = useState<{ q: string; items: ItemSummary[] } | null>(null);
  const revision = useScans((s) => s.revision);
  const play = usePlayItem();
  useEffect(() => {
    if (!q) return;
    let stale = false;
    void backend
      .search(q)
      .then((items) => !stale && setResults({ q, items }))
      .catch(() => !stale && setResults({ q, items: [] }));
    return () => {
      stale = true;
    };
  }, [q, revision]);

  const items = results?.q === q ? results.items : null;
  // Groups in the order of their best result, so the closest match is on top.
  const groups = GROUPS.map((g) => ({ ...g, items: (items ?? []).filter((i) => g.kinds.includes(i.kind)) }))
    .filter((g) => g.items.length)
    .sort((a, b) => (items ?? []).indexOf(a.items[0]!) - (items ?? []).indexOf(b.items[0]!));
  return (
    <>
      <PageHeader title={q ? `Results for “${q}”` : "Search"} subtitle={items ? `${items.length} ${items.length === 1 ? "match" : "matches"} across your libraries` : undefined} />
      {!q && (
        <EmptyState icon={SearchIcon} title="Search your libraries">
          Type in the search box at the top of the sidebar. Press <kbd className="rounded bg-surface-2 px-1.5 py-0.5 text-xs">/</kbd> or{" "}
          <kbd className="rounded bg-surface-2 px-1.5 py-0.5 text-xs">Ctrl K</kbd> to jump there from anywhere.
        </EmptyState>
      )}
      {q && items && items.length === 0 && (
        <EmptyState icon={SearchIcon} title="Nothing found">
          No titles or descriptions match “{q}”. Search looks at every library, but not at files that are not in one.
        </EmptyState>
      )}
      {groups.map((g) => (
        <Section key={g.title} title={g.title}>
          <MediaGrid items={g.items} onPlay={(i) => void play(i)} />
        </Section>
      ))}
    </>
  );
}
