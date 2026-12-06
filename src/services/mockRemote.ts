// Kinora servers for the in-memory mock backend. The preview knows one
// pretend server at studio.local:8686 with the account "demo" / "preview";
// every other address is unreachable.

import type { ItemKind, ItemQuery, ItemSummary, RemoteLibrary, RemoteServer } from "@/types/api";

const HOST = "http://studio.local:8686";
const LIBRARIES: RemoteLibrary[] = [
  { id: 1, name: "Films", kind: "movies" },
  { id: 2, name: "Series", kind: "tv" },
];

function item(id: number, libraryId: number, kind: ItemKind, title: string, extra: Partial<ItemSummary> = {}): ItemSummary {
  return {
    id, libraryId, kind, title, year: null, parentId: null, parentTitle: null, seasonNumber: null, episodeNumber: null,
    episodeNumberEnd: null, trackNumber: null, discNumber: null, runtimeMs: null, rating: null, overview: null, poster: null,
    backdrop: null, addedAt: 1_700_000_000, watched: false, favorite: false, playCount: 0, positionMs: null, childCount: 0,
    unwatchedCount: 0, height: 1080, missing: false, ...extra,
  } as ItemSummary;
}

const ITEMS: ItemSummary[] = [
  item(101, 1, "movie", "Lanterns at Low Tide", { year: 2018, runtimeMs: 6_300_000, positionMs: 1_800_000 }),
  item(102, 1, "movie", "The Quiet Orchard", { year: 2022, runtimeMs: 5_700_000, watched: true }),
  item(201, 2, "show", "Northbound", { year: 2020, childCount: 1, unwatchedCount: 2 }),
  item(202, 2, "season", "Season 1", { parentId: 201, parentTitle: "Northbound", seasonNumber: 1, childCount: 2, unwatchedCount: 2 }),
  item(203, 2, "episode", "The Ferry", { parentId: 202, parentTitle: "Northbound", seasonNumber: 1, episodeNumber: 1, runtimeMs: 2_700_000 }),
  item(204, 2, "episode", "Fog Signals", { parentId: 202, parentTitle: "Northbound", seasonNumber: 1, episodeNumber: 2, runtimeMs: 2_640_000 }),
];

let servers: RemoteServer[] = [];
let nextId = 1;

const invalid = (message: string) => ({ kind: "invalid", message });

function normalise(address: string): string {
  const a = address.trim();
  const m = /^(?:(https?):\/\/)?([^/@\s]+)\/*.*$/i.exec(a);
  if (!m) throw invalid(`invalid address: ${address}`);
  if (a.includes("@")) throw invalid("put the user name in its own field, not in the address");
  return `${(m[1] ?? "http").toLowerCase()}://${m[2]!.toLowerCase()}`;
}

function server(id: unknown): RemoteServer {
  const s = servers.find((x) => x.id === Number(id));
  if (!s) throw { kind: "not_found", message: "server not found" };
  return s;
}

function query(q: ItemQuery): ItemSummary[] {
  let rows = ITEMS.filter((i) => (q.libraryId == null || i.libraryId === q.libraryId) && (q.parentId == null ? true : i.parentId === q.parentId));
  if (q.kinds?.length) rows = rows.filter((i) => q.kinds!.includes(i.kind));
  if (q.ids?.length) rows = rows.filter((i) => q.ids!.includes(i.id));
  if (q.search) rows = rows.filter((i) => i.title.toLowerCase().includes(q.search!.toLowerCase()));
  return q.sort === "number" ? rows.sort((a, b) => (a.episodeNumber ?? 0) - (b.episodeNumber ?? 0)) : rows.sort((a, b) => a.title.localeCompare(b.title));
}

/** The stream locations of a server's items, as the real backend builds them. */
export function remoteLocations(id: unknown, items: number[]): string[] {
  const s = server(id);
  return items.map((i) => `${s.url}/api/items/${i}/stream`);
}

export function remoteCommand(command: string, a: Record<string, unknown>): unknown {
  switch (command) {
    case "remote_servers":
      return [...servers].sort((x, y) => x.name.localeCompare(y.name));
    case "add_remote_server": {
      const url = normalise(String(a.address ?? ""));
      if (url !== HOST) throw invalid("the server cannot be reached");
      if (servers.some((s) => s.url === url)) throw invalid(`${url} is already added`);
      if (a.username !== "demo" || a.password !== "preview") throw invalid("the server refused the user name or password");
      const s: RemoteServer = { id: nextId++, name: String(a.name ?? "").trim() || url.replace(/^https?:\/\//, ""), url, username: "demo", createdAt: Math.floor(Date.now() / 1000) };
      servers.push(s);
      return s;
    }
    case "sign_in_remote_server": {
      const s = server(a.id);
      if (a.password !== "preview") throw invalid("the server refused the user name or password");
      return s;
    }
    case "remove_remote_server":
      server(a.id);
      servers = servers.filter((x) => x.id !== Number(a.id));
      return null;
    case "remote_libraries":
      server(a.id);
      return LIBRARIES;
    case "remote_items":
      return { server: server(a.id), items: query((a.query ?? {}) as ItemQuery) };
    case "remote_item": {
      server(a.id);
      const found = ITEMS.find((i) => i.id === Number(a.item));
      if (!found) throw { kind: "not_found", message: "item not found" };
      return found;
    }
    default:
      return undefined;
  }
}

export function resetRemote() {
  servers = [];
  nextId = 1;
}
