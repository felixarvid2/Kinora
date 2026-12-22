// Collections and playlists for the in-memory mock backend.

import type { CollectionSummary, CollectionView, ItemQuery, ItemSummary, PlaylistEntry, PlaylistSummary, PlaylistView, QueueEntry } from "@/types/api";
import * as lib from "./mockLibrary";

interface Coll { id: number; name: string; description: string | null; filter: ItemQuery | null; items: number[]; updatedAt: number }
interface Pl { id: number; name: string; rules: ItemQuery | null; entries: { id: number; itemId: number | null; location: string | null; title: string | null }[]; updatedAt: number }

const now = () => Math.floor(Date.now() / 1000);
let nextId = 1;
let collections: Coll[] = [];
let playlists: Pl[] = [];

const notFound = (what: string) => ({ kind: "not_found", message: `${what} not found` });
const byId = <T extends { id: number }>(list: T[], id: number, what: string): T => {
  const x = list.find((c) => c.id === id);
  if (!x) throw notFound(what);
  return x;
};
const name = (n: unknown) => {
  const s = String(n ?? "").trim();
  if (!s) throw { kind: "invalid", message: "invalid data: name must not be empty" };
  return s;
};
/** The backend's checks (`check_rules` in `crates/kinora-db/src/lists.rs`). */
const rules = (given: unknown): ItemQuery | null => {
  const q = given as ItemQuery | null | undefined;
  if (!q) return null;
  const bad = (message: string) => ({ kind: "invalid", message: `invalid data: ${message}` });
  const { sort: _sort, descending: _descending, ...filters } = q;
  if (!Object.values(filters).some((v) => (Array.isArray(v) ? v.length : typeof v === "string" ? v.trim() : v))) throw bad("a smart list needs at least one rule");
  const years = [q.minYear, q.maxYear].filter((y) => y != null);
  if (years.some((y) => !Number.isInteger(y))) throw bad("the rules of a smart list are not readable");
  if (years.some((y) => y < 1800 || y > 2200)) throw bad("years in a rule must be between 1800 and 2200");
  if (years.length === 2 && years[0]! > years[1]!) throw bad("the first year is after the last year");
  if (q.limit != null && (q.limit < 1 || q.limit > 1000)) throw bad("the limit must be between 1 and 1000");
  return q;
};
const ordered = (ids: number[]): ItemSummary[] => ids.map((id) => lib.items.find((i) => i.id === id)).filter((i): i is ItemSummary => !!i);

function collectionItems(c: Coll): ItemSummary[] {
  return c.filter ? lib.listItems({ ...c.filter, limit: 1000 }) : ordered(c.items);
}

function summarise(c: Coll): CollectionSummary {
  const items = collectionItems(c);
  return {
    id: c.id, name: c.name, description: c.description, kind: c.filter ? "smart" : "manual", provider: null, filter: c.filter,
    itemCount: items.length, posters: items.map((i) => i.poster).filter((p): p is string => !!p).slice(0, 4), updatedAt: c.updatedAt,
  };
}

/** Playable leaves of an item: a show plays its episodes, an album its tracks. */
function leaves(id: number): ItemSummary[] {
  const item = lib.items.find((i) => i.id === id);
  if (!item) return [];
  if (["movie", "video", "episode", "track"].includes(item.kind)) return [item];
  return lib.items.filter((i) => i.parentId === id).flatMap((c) => leaves(c.id));
}

function entries(p: Pl): PlaylistEntry[] {
  if (p.rules) {
    return lib.listItems({ ...p.rules, limit: 1000 }).map((item, position) => ({ id: null, position, item, location: null, title: item.title }));
  }
  return p.entries.map((e, position) => {
    const item = e.itemId != null ? lib.items.find((i) => i.id === e.itemId) ?? null : null;
    return { id: e.id, position, item, location: e.location, title: item?.title ?? e.title ?? e.location?.split(/[\\/]/).pop() ?? "" };
  });
}

function summarisePlaylist(p: Pl): PlaylistSummary {
  const es = entries(p);
  return {
    id: p.id, name: p.name, kind: p.rules ? "smart" : "standard", rules: p.rules, entryCount: es.length,
    durationMs: es.reduce((sum, e) => sum + (e.item?.runtimeMs ?? 0), 0), updatedAt: p.updatedAt,
  };
}

/** Returns undefined when the command is not a list command. */
export function listCommand(command: string, a: Record<string, unknown>): unknown {
  switch (command) {
    case "list_collections":
      return [...collections].sort((x, y) => x.name.localeCompare(y.name)).map(summarise);
    case "collection": {
      const c = byId(collections, Number(a.id), "collection");
      return { collection: summarise(c), items: collectionItems(c) } satisfies CollectionView;
    }
    case "create_collection": {
      const c: Coll = { id: nextId++, name: name(a.name), description: (a.description as string) || null, filter: rules(a.filter), items: [], updatedAt: now() };
      collections.push(c);
      return summarise(c);
    }
    case "update_collection": {
      const c = byId(collections, Number(a.id), "collection");
      if (a.name != null) c.name = name(a.name);
      if (a.description !== undefined) c.description = (a.description as string) || null;
      if (a.filter != null && c.filter) c.filter = rules(a.filter);
      c.updatedAt = now();
      return summarise(c);
    }
    case "delete_collection":
      collections = collections.filter((c) => c.id !== a.id);
      return null;
    case "add_to_collection": {
      const c = byId(collections, Number(a.id), "collection");
      if (c.filter) throw { kind: "invalid", message: "invalid data: smart collections are defined by their filter" };
      const added = (a.itemIds as number[]).filter((id) => !c.items.includes(id));
      c.items.push(...added);
      return added.length;
    }
    case "remove_from_collection": {
      const c = byId(collections, Number(a.id), "collection");
      c.items = c.items.filter((i) => i !== a.itemId);
      return null;
    }
    case "collections_of_item":
      return collections.filter((c) => !c.filter && c.items.includes(Number(a.itemId))).map((c) => ({ id: c.id, name: c.name }));
    case "list_playlists":
      return [...playlists].sort((x, y) => x.name.localeCompare(y.name)).map(summarisePlaylist);
    case "playlist": {
      const p = byId(playlists, Number(a.id), "playlist");
      return { playlist: summarisePlaylist(p), entries: entries(p) } satisfies PlaylistView;
    }
    case "create_playlist": {
      const p: Pl = { id: nextId++, name: name(a.name), rules: rules(a.rules), entries: [], updatedAt: now() };
      playlists.push(p);
      return summarisePlaylist(p);
    }
    case "update_playlist": {
      const p = byId(playlists, Number(a.id), "playlist");
      if (a.name != null) p.name = name(a.name);
      if (a.rules != null && p.rules) p.rules = rules(a.rules);
      return summarisePlaylist(p);
    }
    case "delete_playlist":
      playlists = playlists.filter((p) => p.id !== a.id);
      return null;
    case "add_to_playlist": {
      const p = byId(playlists, Number(a.id), "playlist");
      if (p.rules) throw { kind: "invalid", message: "invalid data: smart playlists are defined by their rules" };
      const added = (a.itemIds as number[]).flatMap(leaves).map((i) => ({ id: nextId++, itemId: i.id, location: null, title: null }));
      p.entries.push(...added);
      return added.length;
    }
    case "add_locations_to_playlist": {
      const p = byId(playlists, Number(a.id), "playlist");
      const added = (a.entries as { location: string; title?: string | null }[]).map((e) => ({ id: nextId++, itemId: null, location: e.location, title: e.title ?? null }));
      p.entries.push(...added);
      return added.length;
    }
    case "remove_playlist_entry": {
      const p = byId(playlists, Number(a.id), "playlist");
      p.entries = p.entries.filter((e) => e.id !== a.entryId);
      return null;
    }
    case "move_playlist_entry": {
      const p = byId(playlists, Number(a.id), "playlist");
      const from = p.entries.findIndex((e) => e.id === a.entryId);
      if (from < 0) throw notFound("playlist entry");
      const [e] = p.entries.splice(from, 1);
      p.entries.splice(Math.min(Number(a.to), p.entries.length), 0, e!);
      return null;
    }
    case "export_playlist":
      return entries(byId(playlists, Number(a.id), "playlist")).length;
    case "import_playlist": {
      const path = String(a.path);
      const p: Pl = { id: nextId++, name: path.split(/[\\/]/).pop()!.replace(/\.m3u8?$/i, ""), rules: null, entries: [{ id: nextId++, itemId: null, location: "/music/imported.flac", title: "Imported track" }], updatedAt: now() };
      playlists.push(p);
      return { ...summarisePlaylist(p), skipped: 0, truncated: false };
    }
    default:
      return undefined;
  }
}

/** Queue entries for `play_playlist` in the mock. */
export function playlistQueue(id: number): QueueEntry[] {
  return entries(byId(playlists, id, "playlist")).flatMap((e): QueueEntry[] => {
    if (e.item) {
      const d = lib.detail(e.item.id);
      const path = d.files[0]?.path;
      return path ? [{ itemId: d.id, location: path, title: d.title, subtitle: d.parentTitle, kind: d.kind, durationMs: d.runtimeMs }] : [];
    }
    return e.location ? [{ itemId: null, location: e.location, title: e.title, subtitle: null, kind: null, durationMs: null }] : [];
  });
}

export function resetLists() {
  collections = [];
  playlists = [];
  nextId = 1;
}
