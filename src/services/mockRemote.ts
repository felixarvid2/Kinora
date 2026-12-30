// Kinora servers for the in-memory mock backend. The preview knows one
// pretend server at studio.local:8686 with the account "demo" / "preview";
// every other address is unreachable.

import type { Download, SavedStream, ItemKind, ItemQuery, ItemSummary, RemoteLibrary, RemoteServer } from "@/types/api";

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
  if (q.favoritesOnly) rows = rows.filter(i => i.favorite);
  if (q.unwatchedOnly) rows = rows.filter(i => !i.watched);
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
      const s: RemoteServer = { id: nextId++, name: String(a.name ?? "").trim() || url.replace(/^https?:\/\//, ""), url, username: "demo", createdAt: Math.floor(Date.now() / 1000), streamMaxHeight: null };
      servers.push(s);
      return s;
    }
    case "sign_in_remote_server": {
      const s = server(a.id);
      if (a.password !== "preview") throw invalid("the server refused the user name or password");
      return s;
    }
    case "remote_now_playing":
      server(a.id);
      // The demo account administers the pretend server.
      return [
        { user: "demo", client: "Kinora desktop", itemId: 203, title: "The Ferry", positionMs: 754_000, durationMs: 2_820_000, transcoding: false, secondsAgo: 2 },
        { user: "guest", client: "Kinora desktop", itemId: 101, title: "Orchard Light", positionMs: 3_301_000, durationMs: 6_120_000, transcoding: true, secondsAgo: 5 },
      ];
    case "set_remote_stream_quality": {
      const s = server(a.id);
      const h = a.maxHeight == null ? null : Number(a.maxHeight);
      if (h != null && (h < 144 || h > 4320)) throw invalid("the streaming height is from 144 to 4320");
      s.streamMaxHeight = h;
      return s;
    }
    case "remove_remote_server":
      server(a.id);
      servers = servers.filter((x) => x.id !== Number(a.id));
      return null;
    case "remote_libraries":
      server(a.id);
      return LIBRARIES;
    case "remote_resume_row":
      server(a.id);
      return a.next ? [] : ITEMS.filter((item) => item.positionMs);
    case "remote_items":
      return { server: server(a.id), items: query((a.query ?? {}) as ItemQuery), total: null };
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
  resetDownloads();
}

// Downloads in the preview finish at once: there is no real file.

let downloads: Download[] = [];
let nextDownload = 1;

export function downloadCommand(command: string, a: Record<string, unknown>): unknown {
  switch (command) {
    case "downloads":
      return [...downloads].reverse();
    case "download_stream": {
      const s = a.stream as SavedStream;
      if (downloads.some((d) => d.streamLocation === s.location)) throw invalid("This title is already in Downloads");
      const now = Math.floor(Date.now() / 1000);
      const id = nextDownload++;
      const d: Download = {
        id, streamLocation: s.location, streamKind: s.kind, streamFilename: s.filename,
        serverId: 0, itemId: 0, title: s.title, subtitle: s.quality, kind: s.location.includes("/series/") ? "episode" : "movie",
        poster: null, path: `downloads/streams/${id}.mp4`, sizeBytes: 734_003_200, receivedBytes: 734_003_200,
        status: "done", error: null, createdAt: now, completedAt: now, maxHeight: null, progress: null,
      };
      downloads.push(d);
      return d;
    }
    case "download_item": {
      server(a.id);
      const it = ITEMS.find((i) => i.id === Number(a.item));
      if (!it) throw { kind: "not_found", message: "item not found" };
      if (!["movie", "episode", "track", "video"].includes(it.kind)) throw invalid("only films, episodes, tracks and videos can be downloaded");
      if (downloads.some((d) => d.serverId === Number(a.id) && d.itemId === it.id)) throw invalid(`${it.title} is already downloaded or downloading`);
      const d: Download = {
        id: nextDownload++, serverId: Number(a.id), itemId: it.id, title: it.title, subtitle: it.year ? String(it.year) : it.parentTitle,
        kind: it.kind, poster: null, path: `downloads/${a.id}/${it.id}-${it.title}.mkv`, sizeBytes: 734_003_200, receivedBytes: 734_003_200,
        status: "done", error: null, createdAt: Math.floor(Date.now() / 1000), completedAt: Math.floor(Date.now() / 1000),
        maxHeight: a.maxHeight == null ? null : Number(a.maxHeight), progress: a.maxHeight == null ? null : 1,
      };
      if (d.maxHeight != null) d.path = d.path.replace(/\.mkv$/, `-${d.maxHeight}p.mp4`);
      downloads.push(d);
      return d;
    }
    case "pause_download":
    case "resume_download": {
      const d = downloads.find((x) => x.id === Number(a.id));
      if (!d) throw { kind: "not_found", message: "download not found" };
      return d;
    }
    case "remove_download":
      downloads = downloads.filter((x) => x.id !== Number(a.id));
      return null;
    default:
      return undefined;
  }
}

/** The local copy a finished download plays from, in the preview. */
export function downloadLocation(id: unknown): { location: string; title: string } {
  const d = downloads.find((x) => x.id === Number(id));
  if (!d) throw { kind: "not_found", message: "download not found" };
  return { location: d.streamLocation ?? `/preview/data/${d.path}`, title: d.title };
}

export function resetDownloads() {
  downloads = [];
  nextDownload = 1;
}
