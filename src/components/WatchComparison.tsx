import { useState } from "react";
import { ArrowDownToLine, ArrowUpFromLine, ListChecks } from "lucide-react";
import { useLoad } from "@/hooks/useLoad";
import { t, tn } from "@/i18n";
import { backend } from "@/services/backend";
import { profileChanged } from "@/services/profileQueue";
import { animeID, ranges, type Comparison, type Direction, type Service, type WatchTitle } from "@/services/watchHistory";
import { Button, TextInput } from "./ui";

function label(row: WatchTitle) {
  return [row.title, row.year, row.season ? t("Season {n}", { n: row.season }) : t("Movie"),
    row.library ? t("Library") : t("Streams"), row.imdb].filter(Boolean).join(" · ");
}

export function WatchComparison({ service, busy, run }: {
  service: Service; busy: boolean; run: (work: () => Promise<unknown>) => Promise<void>;
}) {
  const { data, error, reload } = useLoad(() => backend.watchAccounts({ action: "titles" }), []);
  const [query, setQuery] = useState("");
  const [key, setKey] = useState("");
  const [media, setMedia] = useState("");
  const [preview, setPreview] = useState<Comparison>();
  const [message, setMessage] = useState("");
  const anime = service === "anilist";
  const provider = anime ? "AniList" : "Trakt";
  const mediaId = anime ? animeID(media) : undefined;
  function reset() { setPreview(undefined); setMessage(""); }

  if (error) return <p role="alert">{t("Could not load local titles.")} <Button onClick={reload}>{t("Retry")}</Button></p>;
  if (!data) return <p>{t("Loading…")}</p>;
  const needle = query.trim().toLocaleLowerCase();
  const titles = data.filter(row => (anime || row.imdb)
    && (!needle || row.title.toLocaleLowerCase().includes(needle) || row.imdb?.includes(needle)));
  const current = titles.find(title => title.key === key);

  function apply(direction: Direction) {
    if (!preview) return;
    const ticket = preview.ticket;
    reset();
    void run(async () => {
      const result = await backend.watchAccounts({ action: "apply", direction, ticket });
      if (direction === "import") {
        profileChanged();
        await reload();
      }
      setMessage(tn(result.count, "Added one watched item to {name}.", "Added {n} watched items to {name}.",
        { name: direction === "import" ? "Kinora" : provider }));
    });
  }

  return (
    <>
      <fieldset disabled={busy} className="min-w-0 space-y-3">
        <p className="text-muted">{anime
          ? t("Match the exact season. AniList counts episodes from 1. Kinora sends only the AniList ID for comparison.")
          : t("Only titles with an IMDb ID appear. Kinora sends the selected ID to Trakt for comparison.")}</p>
        <TextInput className="h-10 w-full" aria-label={t("Filter local titles")} placeholder={t("Filter local titles")}
          value={query} onChange={e => { setQuery(e.target.value); setKey(""); reset(); }} />
        {titles.length ? (
          <label className="block">
            {t("Movie or season")}
            <select className="mt-1 h-11 w-full rounded-lg border border-line bg-surface-2 px-2"
              value={key} onChange={e => { setKey(e.target.value); reset(); }}>
              <option value="">{t("Choose a title…")}</option>
              {titles.slice(0, 120).map(row => <option key={row.key} value={row.key}>{label(row)}</option>)}
            </select>
          </label>
        ) : <p>{t("No matching titles in this profile.")}</p>}
        {titles.length > 120 && <p className="text-xs text-muted">{t("Showing the first 120 results. Type to narrow the list.")}</p>}
        {anime && (
          <label className="block">
            {t("AniList anime ID or link")}
            <TextInput value={media} className="mt-1 h-10 w-full" autoComplete="off" maxLength={300}
              onChange={e => { setMedia(e.target.value); reset(); }} />
          </label>
        )}
        <Button icon={ListChecks} disabled={!current || (anime && !mediaId)} onClick={() => {
          reset();
          void run(async () => setPreview(await backend.watchAccounts({ action: "preview", service, key, mediaId })));
        }}>{t("Compare history")}</Button>
      </fieldset>
      {busy && <p role="status">{t("Working…")}</p>}
      {message && <p role="status" className="text-accent">{message}</p>}
      {preview && <Review comparison={preview} service={provider} apply={apply} />}
    </>
  );
}

function Review({ comparison, service, apply }: {
  comparison: Comparison; service: string; apply: (direction: Direction) => void;
}) {
  const { local, remote, changes } = comparison;
  const items = (list: number[]) => local.season
    ? t("Episodes {numbers}", { numbers: ranges(list) }) : t("Movie");
  return (
    <section aria-label={t("Review changes")} className="space-y-3 rounded-xl border border-line bg-surface-2 p-4 break-words">
      <h3 className="font-semibold">{t("Review changes")}</h3>
      <p>Kinora · {label(local)}</p>
      <p>{service} · {remote}{changes.progress !== null && " · " + t("Progress {n}", { n: changes.progress })}</p>
      {changes.protected.length > 0 && <p className="text-muted">
        {t("In progress and left unchanged")} · {items(changes.protected)}
      </p>}
      {changes.restricted && <p className="text-muted">{t("Kinora skips gaps and leaves paused, dropped and rewatched entries alone.")}</p>}
      {!changes.import.length && !changes.export.length && <p role="status">{t("No changes to apply.")}</p>}
      {(["import", "export"] as const).map(direction => {
        const list = changes[direction];
        if (!list.length) return null;
        return (
          <div className="space-y-2 border-t border-line pt-3" key={direction}>
            <p>{items(list)}</p>
            {direction === "export" && <p className="text-xs text-muted">
              {changes.progress === null ? t("Shares watched dates with Trakt.")
                : changes.complete ? t("Marks the AniList entry as completed.")
                : t("Sets AniList progress to {n}.", { n: list[list.length - 1]! })}
            </p>}
            {list.length > 500 ? <p>{t("Too many entries for one comparison.")}</p> : (
              <Button variant="primary" icon={direction === "import" ? ArrowDownToLine : ArrowUpFromLine}
                onClick={() => apply(direction)}>
                {direction === "import" ? t("Mark watched in Kinora") : t("Update {service}", { service })}
              </Button>
            )}
          </div>
        );
      })}
    </section>
  );
}
