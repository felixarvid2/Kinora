import { useState } from "react";
import type { useStreamSearch } from "@/hooks/useStreamSearch";
import { t } from "@/i18n";
import type { CatalogMeta } from "@/services/openStreams";
import { StreamGrid } from "./StreamGrid";
import { Button, Section } from "./ui";

// Show a short row from each catalogue before expanding either group.
export function StreamSearchResults({ results, onOpen, mixed }: {
  results: ReturnType<typeof useStreamSearch>;
  mixed?: CatalogMeta[];
  onOpen: (item: CatalogMeta, button: HTMLButtonElement) => void;
}) {
  const [expanded, setExpanded] = useState({ movie: false, series: false });
  return (
    <>
      {mixed ? (
        mixed.length > 0 && <StreamGrid label={t("Movies, TV shows and anime")} metas={mixed} onOpen={onOpen} />
      ) : (["movie", "series"] as const).map((kind) => {
        const items = results[kind];
        if (!items.length) return null;
        const title = kind === "movie" ? t("Streams · Movies") : t("Streams · TV shows");
        return (
          <Section key={kind} title={title} action={items.length > 4 && !expanded[kind] ? (
            <Button variant="ghost" onClick={() => setExpanded((prev) => ({ ...prev, [kind]: true }))}>{t("Show more")}</Button>
          ) : undefined}>
            <StreamGrid label={title} metas={expanded[kind] ? items : items.slice(0, 4)} onOpen={onOpen} />
          </Section>
        );
      })}
      {results.pending > 0 && <p className="my-4 text-sm text-muted" role="status">{t("Searching Streams…")}</p>}
      {results.failed && (
        <div className="my-4 flex flex-wrap items-center gap-2 text-sm text-muted">
          {t("Some Streams results are unavailable.")}
          <Button variant="ghost" onClick={results.retry}>{t("Try again")}</Button>
        </div>
      )}
    </>
  );
}
