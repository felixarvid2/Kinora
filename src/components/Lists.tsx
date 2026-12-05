// Shared pieces for collections and playlists: the rules editor for smart
// lists, the create dialog, the poster mosaic and the "Add to…" menu.

import { useEffect, useState } from "react";
import { FolderHeart, FolderPlus, ListMusic, ListPlus, Plus } from "lucide-react";
import { Dialog } from "./Dialog";
import { MenuLabel, Popover } from "./Popover";
import { Button, Chip, IconButton, Segmented, Select, TextInput } from "./ui";
import { artUrl, backend } from "@/services/backend";
import type { CollectionSummary, ItemKind, ItemQuery, ItemSort, PlaylistSummary } from "@/types/api";
import { hueOf } from "@/lib/items";
import { toast } from "@/stores/toasts";

const KIND_OPTIONS: { value: string; label: string; kinds: ItemKind[] }[] = [
  { value: "movies", label: "Movies", kinds: ["movie", "video"] },
  { value: "shows", label: "TV shows", kinds: ["show"] },
  { value: "episodes", label: "Episodes", kinds: ["episode"] },
  { value: "albums", label: "Albums", kinds: ["album"] },
  { value: "tracks", label: "Tracks", kinds: ["track"] },
];

const SORT_OPTIONS: { value: ItemSort; label: string }[] = [
  { value: "title", label: "Title" },
  { value: "added", label: "Date added" },
  { value: "year", label: "Year" },
  { value: "rating", label: "Rating" },
  { value: "last_played", label: "Last played" },
];

const num = (v: string): number | undefined => (v.trim() === "" || Number.isNaN(Number(v)) ? undefined : Number(v));

/** Edits the filter of a smart collection or the rules of a smart playlist. */
export function RulesEditor({ value, onChange }: { value: ItemQuery; onChange: (q: ItemQuery) => void }) {
  const [genres, setGenres] = useState<string[]>([]);
  useEffect(() => {
    void backend.genres().then(setGenres).catch(() => setGenres([]));
  }, []);
  const kind = KIND_OPTIONS.find((k) => k.kinds.join() === value.kinds?.join())?.value ?? "movies";
  const set = (patch: Partial<ItemQuery>) => onChange({ ...value, ...patch });
  return (
    <div className="space-y-4">
      <div>
        <div className="mb-1.5 text-xs font-medium text-muted">Include</div>
        <Select label="Item kind" value={kind} onChange={(v) => set({ kinds: KIND_OPTIONS.find((k) => k.value === v)!.kinds })} options={KIND_OPTIONS} />
      </div>
      <div className="grid grid-cols-2 gap-3">
        <label className="text-xs font-medium text-muted">
          Genre
          <select
            aria-label="Genre"
            value={value.genre ?? ""}
            onChange={(e) => set({ genre: e.target.value || undefined })}
            className="mt-1.5 block h-9 w-full rounded-lg border border-line bg-surface-2 px-3 text-sm text-fg outline-none focus:border-accent"
          >
            <option value="">Any genre</option>
            {genres.map((g) => (
              <option key={g} value={g}>{g}</option>
            ))}
          </select>
        </label>
        <div className="flex gap-2">
          <label className="text-xs font-medium text-muted">
            From year
            <TextInput aria-label="From year" inputMode="numeric" className="mt-1.5 w-full" value={value.minYear ?? ""} onChange={(e) => set({ minYear: num(e.target.value) })} />
          </label>
          <label className="text-xs font-medium text-muted">
            To year
            <TextInput aria-label="To year" inputMode="numeric" className="mt-1.5 w-full" value={value.maxYear ?? ""} onChange={(e) => set({ maxYear: num(e.target.value) })} />
          </label>
        </div>
      </div>
      <div className="flex flex-wrap gap-2">
        <Chip active={!!value.unwatchedOnly} onClick={() => set({ unwatchedOnly: !value.unwatchedOnly || undefined })}>Unwatched only</Chip>
        <Chip active={!!value.favoritesOnly} onClick={() => set({ favoritesOnly: !value.favoritesOnly || undefined })}>Favourites only</Chip>
        <Chip active={value.minHeight === 2000} onClick={() => set({ minHeight: value.minHeight === 2000 ? undefined : 2000 })}>4K only</Chip>
      </div>
      <div className="flex flex-wrap items-end gap-3">
        <label className="text-xs font-medium text-muted">
          <span className="mb-1.5 block">Order by</span>
          <Select label="Order by" value={value.sort ?? "title"} onChange={(v) => set({ sort: v })} options={SORT_OPTIONS} />
        </label>
        <Segmented
          label="Direction"
          value={value.descending ? "desc" : "asc"}
          onChange={(v) => set({ descending: v === "desc" || undefined })}
          options={[{ value: "asc", label: "Ascending" }, { value: "desc", label: "Descending" }]}
        />
        <label className="text-xs font-medium text-muted">
          Limit
          <TextInput aria-label="Limit" inputMode="numeric" placeholder="None" className="mt-1.5 block w-24" value={value.limit ?? ""} onChange={(e) => set({ limit: num(e.target.value) })} />
        </label>
      </div>
    </div>
  );
}

/** Describes a rule set in a few words, e.g. "Movies · Drama · 1990–1999 · unwatched". */
export function describeRules(q: ItemQuery | null): string {
  if (!q) return "";
  const parts = [KIND_OPTIONS.find((k) => k.kinds.join() === q.kinds?.join())?.label ?? "Items"];
  if (q.genre) parts.push(q.genre);
  if (q.minYear || q.maxYear) parts.push(`${q.minYear ?? "…"}–${q.maxYear ?? "…"}`);
  if (q.unwatchedOnly) parts.push("unwatched");
  if (q.favoritesOnly) parts.push("favourites");
  if (q.minHeight) parts.push("4K");
  if (q.limit) parts.push(`first ${q.limit}`);
  return parts.join(" · ");
}

export const DEFAULT_RULES: ItemQuery = { kinds: ["movie", "video"], sort: "title" };

/** Create (or rename / re-define) a collection or playlist. */
export function ListDialog({
  open,
  noun,
  initial,
  manualOnly,
  onClose,
  onSave,
}: {
  open: boolean;
  noun: "collection" | "playlist";
  /** Offer no smart option (when the new list is created to add an item to it). */
  manualOnly?: boolean;
  initial?: { name: string; description?: string | null; rules: ItemQuery | null };
  onClose: () => void;
  onSave: (v: { name: string; description: string | null; rules: ItemQuery | null }) => Promise<void>;
}) {
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [smart, setSmart] = useState(false);
  const [rules, setRules] = useState<ItemQuery>(DEFAULT_RULES);
  const [saving, setSaving] = useState(false);
  useEffect(() => {
    if (!open) return;
    setName(initial?.name ?? "");
    setDescription(initial?.description ?? "");
    setSmart(!!initial?.rules);
    setRules(initial?.rules ?? DEFAULT_RULES);
  }, [open, initial]);
  const editing = !!initial;
  const submit = async () => {
    setSaving(true);
    try {
      await onSave({ name: name.trim(), description: description.trim() || null, rules: smart ? rules : null });
    } catch (e) {
      toast.error((e as Error).message);
    } finally {
      setSaving(false);
    }
  };
  return (
    <Dialog
      open={open}
      title={editing ? `Edit ${noun}` : `New ${noun}`}
      onClose={onClose}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>Cancel</Button>
          <Button variant="primary" disabled={!name.trim() || saving} onClick={() => void submit()}>{editing ? "Save" : "Create"}</Button>
        </>
      }
    >
      <div className="space-y-4">
        <label className="block text-xs font-medium text-muted">
          Name
          <TextInput aria-label="Name" autoFocus className="mt-1.5 block w-full" value={name} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.key === "Enter" && name.trim() && void submit()} />
        </label>
        {noun === "collection" && (
          <label className="block text-xs font-medium text-muted">
            Description
            <TextInput aria-label="Description" className="mt-1.5 block w-full" value={description} onChange={(e) => setDescription(e.target.value)} />
          </label>
        )}
        {!editing && !manualOnly && (
          <Segmented
            label={`${noun} type`}
            value={smart ? "smart" : "manual"}
            onChange={(v) => setSmart(v === "smart")}
            options={[
              { value: "manual", label: noun === "collection" ? "Hand-picked" : "Standard" },
              { value: "smart", label: "Smart" },
            ]}
          />
        )}
        {smart ? (
          <>
            <p className="text-xs leading-relaxed text-muted">
              A smart {noun} fills itself from your libraries with everything that matches these rules, and follows the library as it changes.
            </p>
            <RulesEditor value={rules} onChange={setRules} />
          </>
        ) : (
          !editing && !manualOnly && (
            <p className="text-xs leading-relaxed text-muted">
              Add items from their pages with the {noun === "collection" ? "folder" : "list"} button.
            </p>
          )
        )}
      </div>
    </Dialog>
  );
}

/** Up to four posters in a 2×2 mosaic, or a coloured tile. */
export function Mosaic({ name, posters, icon: Icon }: { name: string; posters: string[]; icon: typeof FolderHeart }) {
  const urls = posters.map(artUrl).filter((u): u is string => !!u);
  const hue = hueOf(name);
  return (
    <div className="relative aspect-square overflow-hidden rounded-xl bg-surface-2 shadow-card ring-1 ring-line transition-[transform,box-shadow] duration-200 group-hover:-translate-y-1 group-hover:ring-accent/50">
      {urls.length ? (
        <div className={urls.length >= 4 ? "grid size-full grid-cols-2 grid-rows-2" : "size-full"}>
          {(urls.length >= 4 ? urls.slice(0, 4) : urls.slice(0, 1)).map((u, i) => (
            <img key={i} src={u} alt="" loading="lazy" className="size-full object-cover" />
          ))}
        </div>
      ) : (
        <div
          aria-hidden
          className="flex size-full items-center justify-center"
          style={{ background: `radial-gradient(110% 90% at 20% 0%, hsl(${hue} 70% 58% / 0.5), transparent 60%), linear-gradient(160deg, hsl(${hue} 35% 22%), hsl(${(hue + 40) % 360} 30% 11%))` }}
        >
          <Icon size={44} className="text-white/30" />
        </div>
      )}
    </div>
  );
}

/** Adds an item to a playlist or a hand-picked collection, or to a new one. */
export function AddToListMenu({ itemId, itemTitle }: { itemId: number; itemTitle: string }) {
  const [playlists, setPlaylists] = useState<PlaylistSummary[]>([]);
  const [collections, setCollections] = useState<CollectionSummary[]>([]);
  const [memberOf, setMemberOf] = useState<number[]>([]);
  const [creating, setCreating] = useState<"collection" | "playlist" | null>(null);
  const load = async () => {
    const [p, c, m] = await Promise.all([backend.listPlaylists(), backend.listCollections(), backend.collectionsOfItem(itemId)]);
    setPlaylists(p.filter((x) => x.kind === "standard"));
    setCollections(c.filter((x) => x.kind === "manual"));
    setMemberOf(m.map((x) => x.id));
  };
  const addToPlaylist = async (p: PlaylistSummary) => {
    try {
      const n = await backend.addToPlaylist(p.id, [itemId]);
      toast.success(n === 1 ? `Added to ${p.name}` : `Added ${n} items to ${p.name}`);
    } catch (e) {
      toast.error((e as Error).message);
    }
  };
  const toggleCollection = async (c: CollectionSummary) => {
    try {
      if (memberOf.includes(c.id)) {
        await backend.removeFromCollection(c.id, itemId);
        toast.info(`Removed from ${c.name}`);
      } else {
        await backend.addToCollection(c.id, [itemId]);
        toast.success(`Added to ${c.name}`);
      }
      await load();
    } catch (e) {
      toast.error((e as Error).message);
    }
  };
  return (
    <>
      <Popover
        side="bottom"
        align="right"
        trigger={(open, toggle) => (
          <IconButton
            icon={ListPlus}
            label="Add to playlist or collection"
            active={open}
            onClick={() => {
              if (!open) void load();
              toggle();
            }}
          />
        )}
      >
        {(close) => (
          <div aria-label="Add to list" className="w-72">
            <MenuLabel>Playlists</MenuLabel>
            {playlists.map((p) => (
              <MenuRow key={p.id} icon={ListMusic} onClick={() => { close(); void addToPlaylist(p); }} hint={`${p.entryCount}`}>{p.name}</MenuRow>
            ))}
            <MenuRow icon={Plus} onClick={() => { close(); setCreating("playlist"); }}>New playlist…</MenuRow>
            <MenuLabel>Collections</MenuLabel>
            {collections.map((c) => (
              <MenuRow key={c.id} icon={FolderHeart} checked={memberOf.includes(c.id)} onClick={() => void toggleCollection(c)} hint={`${c.itemCount}`}>{c.name}</MenuRow>
            ))}
            <MenuRow icon={FolderPlus} onClick={() => { close(); setCreating("collection"); }}>New collection…</MenuRow>
          </div>
        )}
      </Popover>
      <ListDialog
        open={creating !== null}
        noun={creating ?? "playlist"}
        manualOnly
        onClose={() => setCreating(null)}
        onSave={async ({ name, description }) => {
          if (creating === "playlist") {
            const p = await backend.createPlaylist(name, null);
            await addToPlaylist(p);
          } else {
            const c = await backend.createCollection(name, description, null);
            await backend.addToCollection(c.id, [itemId]);
            toast.success(`Added ${itemTitle} to ${c.name}`);
          }
          setCreating(null);
        }}
      />
    </>
  );
}

function MenuRow({ icon: Icon, onClick, children, hint, checked }: { icon: typeof Plus; onClick: () => void; children: React.ReactNode; hint?: string; checked?: boolean }) {
  return (
    <button
      type="button"
      role={checked === undefined ? "menuitem" : "menuitemcheckbox"}
      aria-checked={checked}
      onClick={onClick}
      className="flex w-full items-center gap-2.5 rounded-lg px-2.5 py-2 text-left text-sm text-muted transition-colors hover:bg-surface-3 hover:text-fg aria-checked:text-fg"
    >
      <Icon size={15} className={checked ? "text-accent" : undefined} aria-hidden />
      <span className="flex-1 truncate">{children}</span>
      {checked && <span className="text-xs text-accent">Added</span>}
      {hint && !checked && <span className="text-xs text-faint">{hint}</span>}
    </button>
  );
}
