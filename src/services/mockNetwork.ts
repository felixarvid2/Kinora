// Network locations for the in-memory mock backend. The preview knows one
// pretend server, nas.local, whose share "media" accepts user "demo" with
// password "preview" (or guests); every other server is unreachable.

import type { MediaServer, MediaServerEntry, NetworkEntry, NetworkListing, NetworkSource } from "@/types/api";

// One pretend DLNA server, "Living Room NAS", with a folder view like
// minidlna's.
const DLNA: MediaServer = { location: "http://192.168.1.20:8200/rootDesc.xml", name: "Living Room NAS", udn: "uuid:preview-0001", model: "MiniDLNA" };
const DLNA_TREE: Record<string, MediaServerEntry[]> = {
  "0": [
    { id: "64", title: "Browse Folders", isDir: true, kind: null, url: null, size: null, durationMs: null, childCount: 2, playable: false },
    { id: "2", title: "Video", isDir: true, kind: null, url: null, size: null, durationMs: null, childCount: 1, playable: false },
  ],
  "64": [{ id: "64$0", title: "Movies", isDir: true, kind: null, url: null, size: null, durationMs: null, childCount: 2, playable: false }],
  "2": [{ id: "64$0", title: "Movies", isDir: true, kind: null, url: null, size: null, durationMs: null, childCount: 2, playable: false }],
  "64$0": [
    { id: "64$0$0", title: "Harbour Lights (2019)", isDir: false, kind: "video", url: "http://192.168.1.20:8200/MediaItems/21.mkv", size: 1_468_006_400, durationMs: 6_120_000, childCount: null, playable: true },
    { id: "64$0$1", title: "Paper Satellites (2021)", isDir: false, kind: "video", url: "http://192.168.1.20:8200/MediaItems/22.mkv", size: 734_003_200, durationMs: 5_400_000, childCount: null, playable: true },
    { id: "64$0$2", title: "poster", isDir: false, kind: "image", url: "http://192.168.1.20:8200/MediaItems/23.jpg", size: 220_000, durationMs: null, childCount: null, playable: false },
  ],
};

const TREE: Record<string, [string, number][]> = {
  "": [["Movies", -1], ["TV", -1], ["Readme.txt", 1_200]],
  Movies: [["Harbour Lights (2019)", -1], ["Paper Satellites (2021).mkv", 734_003_200]],
  "Movies/Harbour Lights (2019)": [["Harbour Lights (2019).mkv", 1_468_006_400], ["poster.jpg", 220_000]],
  TV: [["Signal Fires", -1]],
  "TV/Signal Fires": [["Signal Fires S01E01.mkv", 402_653_184], ["Signal Fires S01E02.mkv", 398_458_880]],
};
const PLAYABLE = /\.(mkv|mp4|avi|mov|webm|mp3|flac|m4a)$/i;

let sources: NetworkSource[] = [];
let nextId = 1;

const invalid = (message: string) => ({ kind: "invalid", message });

function parse(uri: string): { server: string; share: string; path: string } {
  const m = /^(?:smb|https?):\/\/([^/@]+)\/([^/]+)\/?(.*)$/i.exec(uri.trim());
  if (!m) throw invalid(`invalid address: ${uri}: expected smb://server/share or https://server/folder`);
  return { server: m[1]!.toLowerCase(), share: m[2]!, path: m[3]!.replace(/\/+$/, "") };
}

function check(uri: string, username: unknown, password: unknown): string {
  const { server, share, path } = parse(uri);
  if (server !== "nas.local") throw invalid(`the server cannot be reached: ${server}`);
  if (share !== "media") throw { kind: "not_found", message: `not found: share ${share}` };
  if (username && (username !== "demo" || password !== "preview")) throw invalid("the server refused the user name or password");
  if (!(path in TREE)) throw { kind: "not_found", message: `not found: ${path}` };
  return path;
}

function listing(source: NetworkSource, sub: string): NetworkListing {
  const base = parse(source.uri).path;
  const full = [base, sub].filter(Boolean).join("/");
  const rows = TREE[full];
  if (!rows) throw { kind: "not_found", message: `not found: ${full}` };
  const here = `${source.uri.replace(/\/+$/, "")}${sub ? `/${sub}` : ""}`;
  const entries: NetworkEntry[] = rows.map(([name, size]) => ({
    name,
    isDir: size < 0,
    size: Math.max(size, 0),
    modified: 1_700_000_000,
    location: `${here}/${name}`,
    playable: size >= 0 && PLAYABLE.test(name),
  }));
  return { source, path: sub, location: here, entries };
}

export function networkCommand(command: string, a: Record<string, unknown>): unknown {
  switch (command) {
    case "network_sources":
      return [...sources].sort((x, y) => x.name.localeCompare(y.name));
    case "test_network_source":
      return TREE[check(String(a.uri ?? ""), a.username, a.password)]!.length;
    case "add_network_source": {
      const name = String(a.name ?? "").trim();
      if (!name) throw invalid("a network location needs a name");
      check(String(a.uri ?? ""), a.username, a.password);
      const s: NetworkSource = {
        id: nextId++,
        name,
        kind: /^https?:/i.test(String(a.uri)) ? "webdav" : "smb",
        uri: String(a.uri).trim().replace(/\/+$/, ""),
        username: (a.username as string) || null,
        createdAt: Math.floor(Date.now() / 1000),
      };
      sources.push(s);
      return s;
    }
    case "rename_network_source": {
      const s = sources.find((x) => x.id === Number(a.id));
      if (!s) throw { kind: "not_found", message: "network source not found" };
      s.name = String(a.name ?? "").trim() || s.name;
      return null;
    }
    case "remove_network_source":
      sources = sources.filter((x) => x.id !== Number(a.id));
      return null;
    case "browse_network": {
      const s = sources.find((x) => x.id === Number(a.id));
      if (!s) throw { kind: "not_found", message: "network source not found" };
      return listing(s, String(a.path ?? "").replace(/^\/+|\/+$/g, ""));
    }
    case "media_servers":
      return [DLNA];
    case "browse_media_server": {
      if (a.location !== DLNA.location) throw invalid("the server cannot be reached");
      const id = String(a.id ?? "0");
      const entries = DLNA_TREE[id];
      if (!entries) throw { kind: "not_found", message: "not found: no such folder on the server" };
      return { server: DLNA, id, entries };
    }
    default:
      return undefined;
  }
}

export function resetNetwork() {
  sources = [];
  nextId = 1;
}
