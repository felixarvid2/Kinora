import { afterEach, describe, expect, it, vi } from "vitest";
import {
  chromecastSupport,
  deleteCustomSource,
  fetchAddonCatalog,
  fetchAddonManifest,
  fetchAddonMeta,
  fetchAddonStreams,
  fetchCustomSources,
  normalizeAddonUrl,
  parseStreams,
  pickCatalog,
  previewCustomSource,
  saveCustomSource,
} from "./openStreams";

afterEach(() => vi.unstubAllGlobals());

describe("add-on addresses", () => {
  it("accepts loopback and private LAN addresses in the forms people paste", () => {
    expect(normalizeAddonUrl("http://127.0.0.1:8787")).toBe("http://127.0.0.1:8787");
    expect(normalizeAddonUrl("127.0.0.1:8787/")).toBe("http://127.0.0.1:8787");
    expect(normalizeAddonUrl("http://localhost:9000/manifest.json")).toBe("http://localhost:9000");
    expect(normalizeAddonUrl("http://127.0.0.1:8787/base/")).toBe("http://127.0.0.1:8787/base");
    expect(normalizeAddonUrl("http://192.168.1.20:8787/manifest.json")).toBe("http://192.168.1.20:8787");
    expect(normalizeAddonUrl("10.0.2.2:8787")).toBe("http://10.0.2.2:8787");
    expect(normalizeAddonUrl("http://172.20.5.7:8787")).toBe("http://172.20.5.7:8787");
    expect(normalizeAddonUrl("http://media.local:8787")).toBe("http://media.local:8787");
  });

  it("refuses other hosts, other schemes and credentials", () => {
    expect(() => normalizeAddonUrl("")).toThrow(/Enter the add-on address/);
    expect(() => normalizeAddonUrl("https://example.com")).toThrow(/this computer/);
    expect(() => normalizeAddonUrl("https://127.0.0.1:8787")).toThrow(/http/);
    expect(() => normalizeAddonUrl("http://example.com:8787")).toThrow(/local network/);
    expect(() => normalizeAddonUrl("http://8.8.8.8:8787")).toThrow(/local network/);
    expect(() => normalizeAddonUrl("http://user:pw@127.0.0.1:8787")).toThrow(/user name or password/);
    expect(() => normalizeAddonUrl("http://127.0.0.1:8787/?x=1")).toThrow(/query string/);
    expect(() => normalizeAddonUrl("not a url at all")).toThrow();
  });
});

describe("stream parsing", () => {
  it("reads the add-on's kinora fields and falls back for generic Stremio streams", () => {
    const parsed = parseStreams([
      {
        name: "Open Streams Torrent\n480p",
        title: "sample.mp4\n64.5 MB · 480p · BitTorrent · Internet Archive",
        url: "http://127.0.0.1:8787/torrent/sample/0",
        behaviorHints: { filename: "sample.mp4", videoSize: 68512128 },
        "x-kinora": { kind: "torrent", quality: "480p", filename: "sample.mp4", size: 68512128, container: "mp4" },
      },
      {
        name: "Other add-on\n1080p",
        title: "Film.1080p.mkv",
        url: "https://cdn.example/film.mkv",
      },
      { url: "ftp://example.com/file.mp4" },
      { infoHash: "0123456789abcdef0123456789abcdef01234567" },
      { url: "file:///etc/passwd" },
    ]);
    expect(parsed.streams).toHaveLength(2);
    const [torrent, generic] = parsed.streams;
    expect(torrent).toMatchObject({ kind: "torrent", quality: "480p", filename: "sample.mp4", size: 68512128, container: "mp4", sourceLabel: "BitTorrent" });
    expect(generic).toMatchObject({ kind: "direct", quality: "1080p", filename: "Film.1080p.mkv", container: "mkv", sourceLabel: "cdn.example" });
  });

  it("accepts magnet links and .torrent URLs as torrents, without losing them", () => {
    const parsed = parseStreams([
      { url: "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Film.mkv", "x-kinora": { kind: "torrent", filename: "Film.mkv", quality: "1080p" } },
      { url: "https://archive.org/download/sample/sample_archive.torrent", behaviorHints: { filename: "sample.mp4" } },
    ]);
    expect(parsed.streams).toHaveLength(2);
    expect(parsed.streams[0]).toMatchObject({ kind: "torrent", url: "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Film.mkv", filename: "Film.mkv", quality: "1080p" });
    expect(parsed.streams[1]).toMatchObject({ kind: "torrent", url: "https://archive.org/download/sample/sample_archive.torrent", filename: "sample.mp4", sourceLabel: "BitTorrent", container: "mp4" });
  });

  it("labels a direct archive.org stream as HTTPS", () => {
    const parsed = parseStreams([{ url: "https://archive.org/download/sample/sample.mp4" }]);
    expect(parsed.streams[0]).toMatchObject({ kind: "direct", sourceLabel: "HTTPS", filename: "sample.mp4", quality: "HTTPS", container: "mp4" });
  });
});

describe("Chromecast source filtering", () => {
  const support = (raw: object) => chromecastSupport(parseStreams([raw]).streams[0]!);

  it("uses the actual video, including Archive torrents, direct URL paths and extensionless add-on links", () => {
    expect(support({ url: "https://archive.org/download/item/item_archive.torrent", behaviorHints: { filename: "film.h264.aac.mp4" } })).toBe("likely");
    expect(support({ url: "https://cdn.example/film%20VP9.WEBM?token=.mkv", title: "Movie" })).toBe("likely");
    expect(support({ url: "http://127.0.0.1:8787/torrent/id/1", "x-kinora": { kind: "torrent", container: "M4V" } })).toBe("likely");
    expect(support({ url: "magnet:?xt=urn:btih:example", title: "Film.1080p.x264", "x-kinora": { container: "torrent" } })).toBe("unknown");
    expect(support({ url: "https://example.test/stream?file=sample.mp4" })).toBe("unknown");
  });

  it.each(["movie.mkv", "film.avi", "live.m3u8", "film.H.265.mp4", "film.HEVC.mp4", "film.10Bit.mp4",
    "film.4K.mp4", "film.DDP5.1.mp4", "film.DTS.mp4", "film.x264.webm", "film.av1.mp4"])("hides %s", (file) => {
    expect(support({ url: "https://example.test/" + file })).toBe("unsupported");
  });

  it("rejects conflicting container and codec hints", () => {
    expect(support({ url: "https://example.test/file.mkv", title: "Movie.mp4" })).toBe("unsupported");
    expect(support({ url: "https://example.test/file.mp4", name: "Provider\n1080p x265" })).toBe("unsupported");
    expect(support({ url: "https://example.test/file.mp4", "x-kinora": { audioCodec: "E-AC-3" } })).toBe("unsupported");
  });
});

describe("add-on requests", () => {
  it("reads a manifest and picks the film catalog first", async () => {
    const fetchMock = vi.fn(async (_input: RequestInfo | URL) =>
      new Response(
        JSON.stringify({
          id: "org.kinora.open-streams",
          name: "Open Streams",
          version: "0.1.0",
          types: ["movie"],
          resources: ["catalog"],
          catalogs: [
            { type: "series", id: "shows", name: "Shows" },
            { type: "movie", id: "open-streams", name: "Open Streams", extra: [{ name: "search", isRequired: false, options: null }] },
          ],
        }),
        { status: 200, headers: { "content-type": "application/json" } },
      ),
    );
    vi.stubGlobal("fetch", fetchMock);
    const manifest = await fetchAddonManifest("http://127.0.0.1:8787/");
    expect(manifest.name).toBe("Open Streams");
    expect(pickCatalog(manifest)).toMatchObject({ type: "movie", id: "open-streams" });
    expect(String(fetchMock.mock.calls[0]![0])).toBe("http://127.0.0.1:8787/manifest.json");
  });

  it("picks the catalog for each tab, falling back for simpler add-ons", () => {
    const manifest = {
      id: "org.kinora.open-streams",
      name: "Open Streams",
      version: "0.1.0",
      types: ["movie", "series"],
      resources: ["catalog"],
      catalogs: [
        { type: "movie", id: "movies-popular", name: "Popular Movies" },
        { type: "movie", id: "movies-newest", name: "Newest Movies" },
        { type: "series", id: "series-popular", name: "Popular Series" },
        { type: "series", id: "series-newest", name: "Newest Series" },
      ],
    };
    expect(pickCatalog(manifest, "movie", "popular")?.id).toBe("movies-popular");
    expect(pickCatalog(manifest, "movie", "newest")?.id).toBe("movies-newest");
    expect(pickCatalog(manifest, "series", "popular")?.id).toBe("series-popular");
    expect(pickCatalog(manifest, "series", "newest")?.id).toBe("series-newest");
    const simple = { ...manifest, catalogs: [{ type: "movie", id: "one", name: "One" }, { type: "movie", id: "two", name: "Two" }] };
    expect(pickCatalog(simple, "movie", "popular")?.id).toBe("one");
    expect(pickCatalog(simple, "movie", "newest")?.id).toBe("two");
    expect(pickCatalog(simple, "series", "popular")).toBeNull();
  });

  it("reads a series with its episode list", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () =>
        new Response(
          JSON.stringify({
            meta: {
              id: "ia:series",
              type: "series",
              name: "A Series",
              videos: [
                { id: "ia:series:1:1", title: "Home Town", season: 1, episode: 1, overview: "S01E01 · 360p" },
                { id: "ia:series:1:2", title: "Stopover", season: 1, episode: 2 },
                { id: 3 },
              ],
            },
          }),
          { status: 200 },
        ),
      ),
    );
    const meta = await fetchAddonMeta("http://127.0.0.1:8787", "series", "ia:series");
    expect(meta.type).toBe("series");
    expect(meta.videos).toEqual([
      { id: "ia:series:1:1", title: "Home Town", season: 1, episode: 1, overview: "S01E01 · 360p" },
      { id: "ia:series:1:2", title: "Stopover", season: 1, episode: 2, overview: undefined },
    ]);
  });

  it("rejects a page that is not an add-on manifest", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response("<html>hello</html>", { status: 200 })));
    await expect(fetchAddonManifest("http://127.0.0.1:8787")).rejects.toThrow(/not JSON/);
    vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify({ hello: "world" }), { status: 200 })));
    await expect(fetchAddonManifest("http://127.0.0.1:8787")).rejects.toThrow(/not a Stremio add-on manifest/);
  });

  it("explains an unreachable add-on and an error answer", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => { throw new TypeError("connection refused"); }));
    await expect(fetchAddonManifest("http://127.0.0.1:8787")).rejects.toThrow(/Could not reach the add-on/);
    vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify({ error: "catalog is closed" }), { status: 404 })));
    await expect(fetchAddonManifest("http://127.0.0.1:8787")).rejects.toThrow(/404: catalog is closed/);
  });

  it("encodes searches in the Stremio extra path segment", async () => {
    let seen = "";
    vi.stubGlobal(
      "fetch",
      vi.fn(async (input: RequestInfo | URL) => {
        seen = String(input);
        return new Response(JSON.stringify({ metas: [{ id: "ia:x", type: "movie", name: "X" }, { id: 7 }] }), { status: 200 });
      }),
    );
    const result = await fetchAddonCatalog("http://127.0.0.1:8787", { type: "movie", id: "open-streams", name: "Open Streams" }, { search: "the general", skip: 24 });
    expect(seen).toBe("http://127.0.0.1:8787/catalog/movie/open-streams/search=the%20general&skip=24.json");
    expect(result.metas.map((m) => m.id)).toEqual(["ia:x"]);
  });

  it("drops streams without an HTTP(S) URL", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => new Response(JSON.stringify({ streams: [{ url: "https://archive.org/a.mp4" }, { url: "javascript:alert(1)" }] }), { status: 200 })),
    );
    const result = await fetchAddonStreams("http://127.0.0.1:8787", "movie", "ia:x");
    expect(result.streams).toHaveLength(1);
  });
});

describe("custom pages", () => {
  it("lists, saves, previews and deletes recipes through the add-on API", async () => {
    const calls: Array<{ url: string; method: string; body?: unknown }> = [];
    vi.stubGlobal(
      "fetch",
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const method = init?.method ?? "GET";
        const body = init?.body ? JSON.parse(String(init.body)) : undefined;
        calls.push({ url, method, body });
        if (url === "http://127.0.0.1:8787/sources" && method === "GET") {
          return new Response(JSON.stringify({ sources: [{ id: "openfilms", name: "Open Films", type: "movie", url: "https://pages.test/films", itemSelector: "article" }] }), { status: 200 });
        }
        if (url === "http://127.0.0.1:8787/sources" && method === "POST") {
          return new Response(JSON.stringify({ source: { ...body, id: "openfilms" } }), { status: 201 });
        }
        if (url === "http://127.0.0.1:8787/sources/openfilms" && method === "PUT") {
          return new Response(JSON.stringify({ source: { ...body, id: "openfilms" } }), { status: 200 });
        }
        if (url === "http://127.0.0.1:8787/sources/preview" && method === "POST") {
          return new Response(
            JSON.stringify({
              source: { id: "openfilms", name: "Open Films", type: "movie", url: "https://pages.test/films" },
              items: [{ id: "cs:openfilms:x", type: "movie", name: "One Film", poster: "https://pages.test/p.jpg" }],
              streams: [{ url: "https://cdn.example/one.mp4", name: "Open Films\n720p", "x-kinora": { kind: "direct", quality: "720p", filename: "one.mp4", container: "mp4" } }],
            }),
            { status: 200 },
          );
        }
        if (url === "http://127.0.0.1:8787/sources/openfilms" && method === "DELETE") {
          return new Response(JSON.stringify({ ok: true }), { status: 200 });
        }
        return new Response(JSON.stringify({ error: "not found" }), { status: 404 });
      }),
    );

    const sources = await fetchCustomSources("http://127.0.0.1:8787");
    expect(sources).toEqual([{ id: "openfilms", name: "Open Films", type: "movie", url: "https://pages.test/films", itemSelector: "article" }]);

    const saved = await saveCustomSource("http://127.0.0.1:8787", { name: "Open Films", url: "https://pages.test/films", type: "movie", itemSelector: "article" });
    expect(saved.id).toBe("openfilms");
    expect(calls.at(-1)).toMatchObject({ method: "POST", url: "http://127.0.0.1:8787/sources" });

    await saveCustomSource("http://127.0.0.1:8787", { name: "Renamed", url: "https://pages.test/films", type: "movie" }, "openfilms");
    expect(calls.at(-1)).toMatchObject({ method: "PUT", url: "http://127.0.0.1:8787/sources/openfilms" });

    const preview = await previewCustomSource("http://127.0.0.1:8787", { name: "Open Films", url: "https://pages.test/films", type: "movie" });
    expect(preview.items[0]).toMatchObject({ name: "One Film", poster: "https://pages.test/p.jpg" });
    expect(preview.streams[0]).toMatchObject({ url: "https://cdn.example/one.mp4", quality: "720p", filename: "one.mp4" });
    expect(preview.streamError).toBeUndefined();

    await deleteCustomSource("http://127.0.0.1:8787", "openfilms");
    expect(calls.at(-1)).toMatchObject({ method: "DELETE", url: "http://127.0.0.1:8787/sources/openfilms" });
  });

  it("keeps the add-on's validation error when a recipe is refused", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify({ error: '"url" must start with http:// or https://' }), { status: 400 })));
    await expect(saveCustomSource("http://127.0.0.1:8787", { name: "Bad", url: "javascript:alert(1)", type: "movie" })).rejects.toThrow(/must start with http/);
  });
});
