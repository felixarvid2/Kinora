import { afterEach, describe, expect, it, vi } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { parseAddonMeta } from "./openStreams";
import { backend } from "./backend";
import { setMockStreamPlugin } from "./mockPlugins";
import { loadStreamPlugin, makeVirtualAddon } from "./streamPlugin";

const SCRIPT = `
var KinoraOpenStreamsPlugin = {
  create: function (host) {
    return {
      manifest: function () { return { id: "org.kinora.test.stream", name: "Test streams", version: "0.1.0" }; },
      catalog: async function (type, id, search, skip) {
        return { metas: [{ id: "ia:sample", type: type, name: search || id + ":" + skip }] };
      },
      meta: async function () { return { meta: { id: "ia:sample", type: "movie", name: "Sample" } }; },
      streams: async function () { return { streams: [{ url: "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567" }] }; },
      listSources: function () { return { sources: [] }; },
      addSource: function () { return { source: {} }; },
      updateSource: function () { return { source: {} }; },
      deleteSource: function () { return { ok: true }; },
      previewSource: async function () { return { items: [] }; },
      subtitles: async function () { return { subtitles: [{ id: "os:1", url: "https://subs.strem.io/en/file/1", lang: "eng", label: "eng release" }] }; },
      host: host,
    };
  },
};
`;

afterEach(() => {
  setMockStreamPlugin(null);
  vi.restoreAllMocks();
});

describe("in-process stream plugin", () => {
  it("loads the installed plugin and answers the add-on routes", async () => {
    setMockStreamPlugin({ id: "org.kinora.test.stream", name: "Test streams", version: "0.1.0", description: "Test" }, SCRIPT);
    const plugin = await loadStreamPlugin();
    expect(plugin?.info.id).toBe("org.kinora.test.stream");
    const handler = makeVirtualAddon(plugin!);
    expect((await handler("/manifest.json")).body).toMatchObject({ name: "Test streams" });
    expect((await handler("/catalog/movie/movies-popular/search=matrix.json")).body).toMatchObject({ metas: [{ name: "matrix" }] });
    expect((await handler("/catalog/movie/movies-popular/skip=33.json")).body).toMatchObject({ metas: [{ name: "movies-popular:33" }] });
    expect((await handler("/stream/movie/ia%3Asample.json")).body).toMatchObject({ streams: [{ url: expect.stringMatching(/^magnet:/) }] });
    expect((await handler("/unknown")).status).toBe(404);
  });

  it("returns null when no stream plugin is installed", async () => {
    expect(await loadStreamPlugin()).toBeNull();
  });
});

async function pluginHost() {
  setMockStreamPlugin({ id: "org.kinora.test.stream", name: "Test streams", version: "0.1.0", description: "Test" }, SCRIPT);
  const plugin = await loadStreamPlugin();
  return (plugin!.api as unknown as { host: { fetch: (url: string, init?: { headers: Record<string, string> }) => Promise<unknown> } }).host;
}

it("shares public title details between the page and episode lookups without caching errors or private responses", async () => {
  const host = await pluginHost();
  const url = "https://v3-cinemeta.strem.io/meta/series/tt1234567.json";
  const page = { url, status: 200, contentType: "application/json", body: JSON.stringify({ meta: { type: "series", name: "Sample", id: "tt1234567" } }) };
  const time = vi.spyOn(Date, "now").mockReturnValue(1000);
  const fetch = vi.spyOn(backend, "streamPluginFetch")
    .mockResolvedValueOnce({ ...page, status: 429 })
    .mockResolvedValueOnce({ ...page, body: "bad json" })
    .mockResolvedValue(page);
  await host.fetch(url);
  await host.fetch(url);
  await Promise.all([host.fetch(url), host.fetch(url)]);
  await host.fetch(url);
  expect(fetch).toHaveBeenCalledTimes(3);
  await host.fetch(url, { headers: { Authorization: "private" } });
  expect(fetch).toHaveBeenCalledTimes(4);
  time.mockReturnValue(62000);
  await host.fetch(url);
  expect(fetch).toHaveBeenCalledTimes(5);
  await (await pluginHost()).fetch(url);
  expect(fetch).toHaveBeenCalledTimes(6);
});

it("shares simultaneous Internet Archive metadata requests, keeping headers and sources separate", async () => {
  const host = await pluginHost();
  const url = "https://archive.org/metadata/demo";
  const headers = { "User-Agent": "Kinora", Accept: "*/*" };
  const fetch = vi.spyOn(backend, "streamPluginFetch").mockResolvedValue({ url, status: 200, contentType: null, body: "{}" });
  await Promise.all([host.fetch(url, { headers }), host.fetch(url, { headers }), host.fetch(url)]);
  expect(fetch).toHaveBeenCalledTimes(2);
  const stream = "https://archive.org/download/demo/demo.mp4";
  await Promise.all([host.fetch(stream), host.fetch(stream)]);
  expect(fetch).toHaveBeenCalledTimes(4);
});

it("reuses several recently visited public titles without saving redirects", async () => {
  const host = await pluginHost();
  const first = "https://v3-cinemeta.strem.io/meta/movie/tt1122334.json";
  const second = "https://v3-cinemeta.strem.io/meta/movie/tt5544332.json";
  const redirect = "https://v3-cinemeta.strem.io/meta/movie/tt9988765.json";
  const fetch = vi.spyOn(backend, "streamPluginFetch").mockImplementation(async (_, { url }) => ({
    url: url === redirect ? url + "?secret=temp" : url, status: 200, contentType: "application/json",
    body: JSON.stringify({ meta: { type: "movie", name: "Example", id: url.split("/").pop()!.split(".")[0] } }),
  }));
  for (const link of [first, second, first, second, redirect, redirect]) await host.fetch(link);
  expect(fetch).toHaveBeenCalledTimes(4);
});

it("preserves air dates and safe stills through the shipped plugin without another metadata request", async () => {
  const script = readFileSync(join(process.cwd(), "plugins/open-streams/plugin.js"), "utf8");
  setMockStreamPlugin({ id: "org.kinora.open-streams", name: "Open Streams", version: "1.0.0", description: "" }, script);
  const id = "tt1234567";
  const released = "2029-01-19T13:00:00Z";
  const thumbnail = "https://example.test/1.jpg";
  const videos = [
    { id: id + ":1:1", season: 1, number: 1, title: "Test", released, thumbnail },
    { id: id + ":1:2", season: 1, number: 2, released: "invalid", thumbnail: "data:image/png;base64,xxx" },
    { id: "tt9999999:1:3", season: 1, number: 3, released, thumbnail },
  ];
  const fetch = vi.spyOn(backend, "streamPluginFetch").mockImplementation(async (_, { url }) => ({
    url, contentType: "application/json", status: 200, body: JSON.stringify({ meta: { name: "Sample", type: "series", id, videos } }),
  }));
  const plugin = await loadStreamPlugin();
  const data = parseAddonMeta(await plugin!.api.meta("series", id), "series");
  expect(data.videos).toMatchObject([
    { title: "Test", released, thumbnail }, { released: undefined, thumbnail: undefined }, { released: undefined, thumbnail: undefined },
  ]);
  expect(fetch).toHaveBeenCalledTimes(1);
});
