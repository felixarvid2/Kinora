// Shared pieces for collections and playlists: the rules editor for smart
// lists, the create dialog, the poster mosaic and the "Add to…" menu.

import { useEffect, useState } from "react";
import { FolderHeart, FolderPlus, ListMusic, ListPlus, Plus } from "lucide-react";
import { Dialog } from "./Dialog";
import { MenuLabel, Popover } from "./Popover";
import { Button, Chip, IconButton, Segmented, Select, TextInput } from "./ui";
import { artUrl, backend } from "@/services/backend";
import type { CollectionSummary, ItemKind, ItemQuery, ItemSort, PlaylistSummary } from "@/types/api";
import { explain } from "@/lib/errors";
import { hueOf } from "@/lib/items";
import { toast } from "@/stores/toasts";
import { msg, t } from "@/i18n";

const KIND_OPTIONS: { value: string; label: string; kinds: ItemKind[] }[] = [
  { value: "movies", label: msg("Movies"), kinds: ["movie", "video"] },
  { value: "shows", label: msg("TV shows"), kinds: ["show"] },
  { value: "episodes", label: msg("Episodes"), kinds: ["episode"] },
  { value: "albums", label: msg("Albums"), kinds: ["album"] },
  { value: "tracks", label: msg("Tracks"), kinds: ["track"] },
];

const SORT_OPTIONS: { value: ItemSort; label: string }[] = [
  { value: "title", label: msg("Title") },
  { value: "added", label: msg("Date added") },
  { value: "year", label: msg("Year") },
  { value: "rating", label: msg("Rating") },
  { value: "last_played", label: msg("Last played") },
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
        <div className="mb-1.5 text-xs font-medium text-muted">{t("Include")}</div>
        <Select
          label={t("Item kind")}
          value={kind}
          onChange={(v) => set({ kinds: KIND_OPTIONS.find((k) => k.value === v)!.kinds })}
          options={KIND_OPTIONS.map((o) => ({ ...o, label: t(o.label) }))}
        />
      </div>
      <div className="grid grid-cols-2 gap-3">
        <label className="text-xs font-medium text-muted">
          {t("Genre")}
          <select
            aria-label={t("Genre")}
            value={value.genre ?? ""}
            onChange={(e) => set({ genre: e.target.value || undefined })}
            className="mt-1.5 block h-9 w-full rounded-lg border border-line bg-surface-2 px-3 text-sm text-fg outline-none focus:border-accent"
          >
            <option value="">{t("Any genre")}</option>
            {genres.map((g) => (
              <option key={g} value={g}>{g}</option>
            ))}
          </select>
        </label>
        <div className="flex gap-2">
          <label className="text-xs font-medium text-muted">
            {t("From year")}
            <TextInput aria-label={t("From year")} inputMode="numeric" className="mt-1.5 w-full" value={value.minYear ?? ""} onChange={(e) => set({ minYear: num(e.target.value) })} />
          </label>
          <label className="text-xs font-medium text-muted">
            {t("To year")}
            <TextInput aria-label={t("To year")} inputMode="numeric" className="mt-1.5 w-full" value={value.maxYear ?? ""} onChange={(e) => set({ maxYear: num(e.target.value) })} />
          </label>
        </div>
      </div>
      <div className="flex flex-wrap gap-2">
        <Chip active={!!value.unwatchedOnly} onClick={() => set({ unwatchedOnly: !value.unwatchedOnly || undefined })}>{t("Unwatched only")}</Chip>
        <Chip active={!!value.favoritesOnly} onClick={() => set({ favoritesOnly: !value.favoritesOnly || undefined })}>{t("Favourites only")}</Chip>
        <Chip active={value.minHeight === 2000} onClick={() => set({ minHeight: value.minHeight === 2000 ? undefined : 2000 })}>{t("4K only")}</Chip>
      </div>
      <div className="flex flex-wrap items-end gap-3">
        <label className="text-xs font-medium text-muted">
          <span className="mb-1.5 block">{t("Order by")}</span>
          <Select label={t("Order by")} value={value.sort ?? "title"} onChange={(v) => set({ sort: v })} options={SORT_OPTIONS.map((o) => ({ ...o, label: t(o.label) }))} />
        </label>
        <Segmented
          label={t("Direction")}
          value={value.descending ? "desc" : "asc"}
          onChange={(v) => set({ descending: v === "desc" || undefined })}
          options={[{ value: "asc", label: t("Ascending") }, { value: "desc", label: t("Descending") }]}
        />
        <label className="text-xs font-medium text-muted">
          {t("Limit")}
          <TextInput aria-label={t("Limit")} inputMode="numeric" placeholder={t("None")} className="mt-1.5 block w-24" value={value.limit ?? ""} onChange={(e) => set({ limit: num(e.target.value) })} />
        </label>
      </div>
    </div>
  );
}

/** Describes a rule set in a few words, e.g. "Movies · Drama · 1990–1999 · unwatched". */
export function describeRules(q: ItemQuery | null): string {
  if (!q) return "";
  const kind = KIND_OPTIONS.find((k) => k.kinds.join() === q.kinds?.join())?.label;
  const parts = [kind ? t(kind) : t("Items")];
  if (q.genre) parts.push(q.genre);
  if (q.minYear || q.maxYear) parts.push(`${q.minYear ?? "…"}–${q.maxYear ?? "…"}`);
  if (q.unwatchedOnly) parts.push(t("unwatched"));
  if (q.favoritesOnly) parts.push(t("favourites"));
  if (q.minHeight) parts.push("4K");
  if (q.limit) parts.push(t("first {n}", { n: q.limit }));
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
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    if (!open) return;
    setError(null);
    setName(initial?.name ?? "");
    setDescription(initial?.description ?? "");
    setSmart(!!initial?.rules);
    setRules(initial?.rules ?? DEFAULT_RULES);
  }, [open, initial]);
  const editing = !!initial;
  const submit = async () => {
    setSaving(true);
    setError(null);
    try {
      await onSave({ name: name.trim(), description: description.trim() || null, rules: smart ? rules : null });
    } catch (e) {
      setError(explain((e as Error).message));
    } finally {
      setSaving(false);
    }
  };
  return (
    <Dialog
      open={open}
      title={noun === "collection" ? (editing ? t("Edit collection") : t("New collection")) : editing ? t("Edit playlist") : t("New playlist")}
      onClose={onClose}
      footer={
        <>
          {/* Beside the buttons: the rules above may be scrolled away. */}
          {error && <p role="alert" className="flex-1 self-center text-sm text-danger">{error}</p>}
          <Button variant="ghost" onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" disabled={!name.trim() || saving} onClick={() => void submit()}>{editing ? t("Save") : t("Create")}</Button>
        </>
      }
    >
      <div className="space-y-4">
        <label className="block text-xs font-medium text-muted">
          {t("Name")}
          <TextInput aria-label={t("Name")} autoFocus className="mt-1.5 block w-full" value={name} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.key === "Enter" && name.trim() && void submit()} />
        </label>
        {noun === "collection" && (
          <label className="block text-xs font-medium text-muted">
            {t("Description")}
            <TextInput aria-label={t("Description")} className="mt-1.5 block w-full" value={description} onChange={(e) => setDescription(e.target.value)} />
          </label>
        )}
        {!editing && !manualOnly && (
          <Segmented
            label={noun === "collection" ? t("Collection type") : t("Playlist type")}
            value={smart ? "smart" : "manual"}
            onChange={(v) => setSmart(v === "smart")}
            options={[
              { value: "manual", label: noun === "collection" ? t("Hand-picked") : t("Standard") },
              { value: "smart", label: t("Smart") },
            ]}
          />
        )}
        {smart ? (
          <>
            <p className="text-xs leading-relaxed text-muted">
              {noun === "collection"
                ? t("A smart collection fills itself from your libraries with everything that matches these rules, and follows the library as it changes.")
                : t("A smart playlist fills itself from your libraries with everything that matches these rules, and follows the library as it changes.")}
            </p>
            <RulesEditor value={rules} onChange={setRules} />
          </>
        ) : (
          !editing && !manualOnly && (
            <p className="text-xs leading-relaxed text-muted">
              {noun === "collection" ? t("Add items from their pages with the folder button.") : t("Add items from their pages with the list button.")}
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
      toast.success(n === 1 ? t("Added to {name}", { name: p.name }) : t("Added {n} items to {name}", { n, name: p.name }));
    } catch (e) {
      toast.error((e as Error).message);
    }
  };
  const toggleCollection = async (c: CollectionSummary) => {
    try {
      if (memberOf.includes(c.id)) {
        await backend.removeFromCollection(c.id, itemId);
        toast.info(t("Removed from {name}", { name: c.name }));
      } else {
        await backend.addToCollection(c.id, [itemId]);
        toast.success(t("Added to {name}", { name: c.name }));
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
            label={t("Add to playlist or collection")}
            active={open}
            onClick={() => {
              if (!open) void load();
              toggle();
            }}
          />
        )}
      >
        {(close) => (
          <div aria-label={t("Add to list")} className="w-72">
            <MenuLabel>{t("Playlists")}</MenuLabel>
            {playlists.map((p) => (
              <MenuRow key={p.id} icon={ListMusic} onClick={() => { close(); void addToPlaylist(p); }} hint={`${p.entryCount}`}>{p.name}</MenuRow>
            ))}
            <MenuRow icon={Plus} onClick={() => { close(); setCreating("playlist"); }}>{t("New playlist…")}</MenuRow>
            <MenuLabel>{t("Collections")}</MenuLabel>
            {collections.map((c) => (
              <MenuRow key={c.id} icon={FolderHeart} checked={memberOf.includes(c.id)} onClick={() => void toggleCollection(c)} hint={`${c.itemCount}`}>{c.name}</MenuRow>
            ))}
            <MenuRow icon={FolderPlus} onClick={() => { close(); setCreating("collection"); }}>{t("New collection…")}</MenuRow>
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
            toast.success(t("Added {title} to {name}", { title: itemTitle, name: c.name }));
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
      {checked && <span className="text-xs text-accent">{t("Added")}</span>}
      {hint && !checked && <span className="text-xs text-faint">{hint}</span>}
    </button>
  );
}
