import { useState } from "react";
import { Link, useNavigate, useParams } from "react-router";
import { EyeOff, Film, FolderHeart, FolderPlus, ListPlus, Pencil, Play, Sparkles, Trash2, X } from "lucide-react";
import { Button, EmptyState, ErrorState, IconButton, PageHeader } from "@/components/ui";
import { MediaGrid, VirtualMediaGrid } from "@/components/Media";
import { ListDialog, Mosaic, describeRules } from "@/components/Lists";
import { backend } from "@/services/backend";
import type { CollectionSummary } from "@/types/api";
import { useScans } from "@/stores/scans";
import { toast } from "@/stores/toasts";
import { isMissing, useLoad } from "@/hooks/useLoad";
import { usePlayItem } from "@/hooks/usePlayItem";
import { usePlayer } from "@/stores/player";
import { isPlayable } from "@/lib/items";
import { t, tn } from "@/i18n";

/** "Series from TMDB" and the like, for provider collections. */
export function seriesSource(c: CollectionSummary): string | null {
  if (c.kind !== "provider") return null;
  return c.provider === "nfo" ? t("Series from NFO files") : t("Series from {source}", { source: c.provider === "tmdb" ? "TMDB" : (c.provider ?? t("a provider")) });
}

export function CollectionsPage() {
  const [creating, setCreating] = useState(false);
  const revision = useScans((s) => s.revision);
  const navigate = useNavigate();
  const { data: list, error, reload } = useLoad(backend.listCollections, [revision]);
  return (
    <>
      <PageHeader
        title={t("Collections")}
        subtitle={t("Your own groupings, smart collections that keep themselves up to date, and film series found by metadata.")}
        actions={<Button variant="primary" icon={FolderPlus} onClick={() => setCreating(true)}>{t("New collection")}</Button>}
      />
      {error && <ErrorState error={error} onRetry={reload} />}
      {list && list.length === 0 && (
        <EmptyState icon={FolderHeart} title={t("No collections yet")} action={<Button icon={FolderPlus} onClick={() => setCreating(true)}>{t("New collection")}</Button>}>
          {t("Group films into a series, gather comfort shows, or create a smart collection such as “unwatched dramas from the nineties”.")}
        </EmptyState>
      )}
      {list && list.length > 0 && (
        <div className="grid gap-x-5 gap-y-7" style={{ gridTemplateColumns: "repeat(auto-fill, minmax(180px, 1fr))" }}>
          {list.map((c) => (
            <Link key={c.id} to={`/collections/${c.id}`} className="group block min-w-0 rounded-xl focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent">
              <Mosaic name={c.name} posters={c.posters} icon={c.kind === "smart" ? Sparkles : c.kind === "provider" ? Film : FolderHeart} />
              <div className="mt-2.5 flex items-center gap-1.5 truncate text-sm font-medium">
                {c.kind === "smart" && <Sparkles size={13} className="shrink-0 text-accent" aria-label={t("Smart collection")} />}
                {c.kind === "provider" && <Film size={13} className="shrink-0 text-accent" aria-label={t("Film series")} />}
                <span className="truncate">{c.name}</span>
              </div>
              <div className="truncate text-xs text-muted">
                {tn(c.itemCount, "{n} item", "{n} items")}
                {c.kind === "smart" && ` · ${describeRules(c.filter)}`}
                {c.kind === "provider" && ` · ${seriesSource(c)}`}
              </div>
            </Link>
          ))}
        </div>
      )}
      <ListDialog
        open={creating}
        noun="collection"
        onClose={() => setCreating(false)}
        onSave={async ({ name, description, rules }) => {
          const c = await backend.createCollection(name, description, rules);
          setCreating(false);
          navigate(`/collections/${c.id}`);
        }}
      />
    </>
  );
}

export function CollectionDetailPage() {
  const id = Number(useParams().id);
  const [editing, setEditing] = useState(false);
  const revision = useScans((s) => s.revision);
  const navigate = useNavigate();
  const play = usePlayItem();
  const { data: view, error, reload: load } = useLoad(() => backend.collection(id), [id, revision]);

  if (isMissing(error)) {
    return (
      <EmptyState page icon={FolderHeart} title={t("Collection not found")} action={<Button onClick={() => navigate("/collections")}>{t("All collections")}</Button>}>
        {t("It may have been deleted.")}
      </EmptyState>
    );
  }
  if (!view) return error && <ErrorState page error={error} onRetry={load} />;
  const c = view.collection;
  const playable = view.items.filter((i) => !i.missing);
  const act = async (f: () => Promise<unknown>): Promise<boolean> => {
    try {
      await f();
      return true;
    } catch (e) {
      toast.error((e as Error).message);
      return false;
    }
  };
  const playAll = async () => {
    if (!playable.length) return;
    if (await usePlayer.getState().playItems(playable.map((i) => i.id))) navigate("/player");
  };
  return (
    <>
      <PageHeader
        title={c.name}
        subtitle={[c.description, c.kind === "smart" ? t("Smart: {rules}", { rules: describeRules(c.filter) }) : null, seriesSource(c), tn(c.itemCount, "{n} item", "{n} items")].filter(Boolean).join(" · ")}
        actions={
          <>
            <Button variant="primary" icon={Play} disabled={!playable.length} onClick={() => void playAll()}>{t("Play all")}</Button>
            <IconButton icon={ListPlus} label={t("Add all to queue")} disabled={!playable.length} onClick={() => void usePlayer.getState().enqueue(playable.map((i) => i.id), false)} />
            <IconButton icon={Pencil} label={t("Edit collection")} onClick={() => setEditing(true)} />
            {c.kind === "provider" ? (
              <IconButton
                icon={EyeOff}
                label={t("Hide series")}
                onClick={async () => {
                  if (!window.confirm(t("Hide the series “{name}”? It will not come back when metadata is refreshed. The items stay in your library.", { name: c.name }))) return;
                  if (!(await act(() => backend.deleteCollection(c.id)))) return;
                  toast.info(t("Hid {name}", { name: c.name }));
                  navigate("/collections");
                }}
              />
            ) : (
              <IconButton
                icon={Trash2}
                label={t("Delete collection")}
                onClick={async () => {
                  if (!window.confirm(t("Delete the collection “{name}”? The items stay in your library.", { name: c.name }))) return;
                  if (!(await act(() => backend.deleteCollection(c.id)))) return;
                  toast.info(t("Deleted {name}", { name: c.name }));
                  navigate("/collections");
                }}
              />
            )}
          </>
        }
      />
      {error && <ErrorState error={error} onRetry={load} />}
      {c.itemCount > view.items.length && view.items.length > 0 && (
        <p role="note" className="mb-5 text-sm text-muted">
          {t("Showing the first {n} of {total}. A smart collection lists at most {n} items; narrow its rules to see the rest.", { n: view.items.length, total: c.itemCount })}
        </p>
      )}
      {view.items.length === 0 ? (
        <EmptyState icon={FolderHeart} title={c.kind === "smart" ? t("Nothing matches these rules") : t("This collection is empty")}>
          {c.kind === "smart" ? t("Edit the rules, or add more to your libraries.") : t("Open a movie, show or album and use “Add to playlist or collection”.")}
        </EmptyState>
      ) : c.kind === "manual" ? (
        <div className="grid gap-x-5 gap-y-7" style={{ gridTemplateColumns: "repeat(auto-fill, minmax(150px, 1fr))" }}>
          {view.items.map((i) => (
            <div key={i.id} className="group/remove relative">
              <MediaGrid items={[i]} onPlay={(x) => void play(x)} />
              <button
                type="button"
                aria-label={t("Remove {title} from the collection", { title: i.title })}
                title={t("Remove from collection")}
                onClick={async () => {
                  await act(() => backend.removeFromCollection(c.id, i.id));
                  void load();
                }}
                className="absolute top-2 left-2 flex size-7 items-center justify-center rounded-full bg-black/65 text-white opacity-0 backdrop-blur transition-opacity group-hover/remove:opacity-100 hover:bg-danger focus-visible:opacity-100 touch:opacity-100"
              >
                <X size={14} />
              </button>
            </div>
          ))}
        </div>
      ) : (
        <VirtualMediaGrid items={view.items} onPlay={(x) => void (isPlayable(x.kind) ? play(x) : navigate(`/item/${x.id}`))} />
      )}
      <ListDialog
        open={editing}
        noun="collection"
        initial={{ name: c.name, description: c.description, rules: c.filter }}
        onClose={() => setEditing(false)}
        onSave={async ({ name, description, rules }) => {
          await backend.updateCollection(c.id, name, description ?? "", rules);
          setEditing(false);
          void load();
        }}
      />
    </>
  );
}
