import { useCallback, useEffect, useState } from "react";
import { Link, useNavigate, useParams } from "react-router";
import { EyeOff, Film, FolderHeart, FolderPlus, ListPlus, Pencil, Play, Sparkles, Trash2, X } from "lucide-react";
import { Button, EmptyState, IconButton, PageHeader } from "@/components/ui";
import { MediaGrid } from "@/components/Media";
import { ListDialog, Mosaic, describeRules } from "@/components/Lists";
import { backend } from "@/services/backend";
import type { CollectionSummary, CollectionView } from "@/types/api";
import { useScans } from "@/stores/scans";
import { toast } from "@/stores/toasts";
import { usePlayItem } from "@/hooks/usePlayItem";
import { usePlayer } from "@/stores/player";
import { isPlayable } from "@/lib/items";

/** "Series from TMDB" and the like, for provider collections. */
export function seriesSource(c: CollectionSummary): string | null {
  if (c.kind !== "provider") return null;
  return c.provider === "nfo" ? "Series from NFO files" : `Series from ${c.provider === "tmdb" ? "TMDB" : (c.provider ?? "a provider")}`;
}

export function CollectionsPage() {
  const [list, setList] = useState<CollectionSummary[] | null>(null);
  const [creating, setCreating] = useState(false);
  const revision = useScans((s) => s.revision);
  const navigate = useNavigate();
  const load = useCallback(() => backend.listCollections().then(setList).catch(() => setList([])), []);
  useEffect(() => {
    void load();
  }, [load, revision]);
  return (
    <>
      <PageHeader
        title="Collections"
        subtitle="Your own groupings, smart collections that keep themselves up to date, and film series found by metadata."
        actions={<Button variant="primary" icon={FolderPlus} onClick={() => setCreating(true)}>New collection</Button>}
      />
      {list && list.length === 0 && (
        <EmptyState icon={FolderHeart} title="No collections yet" action={<Button icon={FolderPlus} onClick={() => setCreating(true)}>New collection</Button>}>
          Group films into a series, gather comfort shows, or create a smart collection such as “unwatched dramas from the nineties”.
        </EmptyState>
      )}
      {list && list.length > 0 && (
        <div className="grid gap-x-5 gap-y-7" style={{ gridTemplateColumns: "repeat(auto-fill, minmax(180px, 1fr))" }}>
          {list.map((c) => (
            <Link key={c.id} to={`/collections/${c.id}`} className="group block min-w-0 rounded-xl focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent">
              <Mosaic name={c.name} posters={c.posters} icon={c.kind === "smart" ? Sparkles : c.kind === "provider" ? Film : FolderHeart} />
              <div className="mt-2.5 flex items-center gap-1.5 truncate text-sm font-medium">
                {c.kind === "smart" && <Sparkles size={13} className="shrink-0 text-accent" aria-label="Smart collection" />}
                {c.kind === "provider" && <Film size={13} className="shrink-0 text-accent" aria-label="Film series" />}
                <span className="truncate">{c.name}</span>
              </div>
              <div className="truncate text-xs text-muted">
                {c.itemCount} {c.itemCount === 1 ? "item" : "items"}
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
  const [view, setView] = useState<CollectionView | null>(null);
  const [missing, setMissing] = useState(false);
  const [editing, setEditing] = useState(false);
  const revision = useScans((s) => s.revision);
  const navigate = useNavigate();
  const play = usePlayItem();
  const load = useCallback(
    () =>
      backend
        .collection(id)
        .then((v) => {
          setView(v);
          setMissing(false);
        })
        .catch(() => setMissing(true)),
    [id],
  );
  useEffect(() => {
    void load();
  }, [load, revision]);

  if (missing) {
    return (
      <EmptyState icon={FolderHeart} title="Collection not found" action={<Button onClick={() => navigate("/collections")}>All collections</Button>}>
        It may have been deleted.
      </EmptyState>
    );
  }
  if (!view) return null;
  const c = view.collection;
  const playable = view.items.filter((i) => !i.missing);
  const playAll = async () => {
    if (!playable.length) return;
    if (await usePlayer.getState().playItems(playable.map((i) => i.id))) navigate("/player");
  };
  return (
    <>
      <PageHeader
        title={c.name}
        subtitle={[c.description, c.kind === "smart" ? `Smart: ${describeRules(c.filter)}` : null, seriesSource(c), `${c.itemCount} ${c.itemCount === 1 ? "item" : "items"}`].filter(Boolean).join(" · ")}
        actions={
          <>
            <Button variant="primary" icon={Play} disabled={!playable.length} onClick={() => void playAll()}>Play all</Button>
            <IconButton icon={ListPlus} label="Add all to queue" disabled={!playable.length} onClick={() => void usePlayer.getState().enqueue(playable.map((i) => i.id), false)} />
            <IconButton icon={Pencil} label="Edit collection" onClick={() => setEditing(true)} />
            {c.kind === "provider" ? (
              <IconButton
                icon={EyeOff}
                label="Hide series"
                onClick={async () => {
                  if (!window.confirm(`Hide the series “${c.name}”? It will not come back when metadata is refreshed. The items stay in your library.`)) return;
                  await backend.deleteCollection(c.id);
                  toast.info(`Hid ${c.name}`);
                  navigate("/collections");
                }}
              />
            ) : (
              <IconButton
                icon={Trash2}
                label="Delete collection"
                onClick={async () => {
                  if (!window.confirm(`Delete the collection “${c.name}”? The items stay in your library.`)) return;
                  await backend.deleteCollection(c.id);
                  toast.info(`Deleted ${c.name}`);
                  navigate("/collections");
                }}
              />
            )}
          </>
        }
      />
      {view.items.length === 0 ? (
        <EmptyState icon={FolderHeart} title={c.kind === "smart" ? "Nothing matches these rules" : "This collection is empty"}>
          {c.kind === "smart" ? "Edit the rules, or add more to your libraries." : "Open a movie, show or album and use “Add to playlist or collection”."}
        </EmptyState>
      ) : c.kind === "manual" ? (
        <div className="grid gap-x-5 gap-y-7" style={{ gridTemplateColumns: "repeat(auto-fill, minmax(150px, 1fr))" }}>
          {view.items.map((i) => (
            <div key={i.id} className="group/remove relative">
              <MediaGrid items={[i]} onPlay={(x) => void play(x)} />
              <button
                type="button"
                aria-label={`Remove ${i.title} from the collection`}
                title="Remove from collection"
                onClick={async () => {
                  await backend.removeFromCollection(c.id, i.id);
                  void load();
                }}
                className="absolute top-2 left-2 flex size-7 items-center justify-center rounded-full bg-black/65 text-white opacity-0 backdrop-blur transition-opacity group-hover/remove:opacity-100 hover:bg-danger focus-visible:opacity-100"
              >
                <X size={14} />
              </button>
            </div>
          ))}
        </div>
      ) : (
        <MediaGrid items={view.items} onPlay={(x) => void (isPlayable(x.kind) ? play(x) : navigate(`/item/${x.id}`))} />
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
