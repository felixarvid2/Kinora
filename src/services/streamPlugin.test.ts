import { afterEach, describe, expect, it } from "vitest";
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

afterEach(() => setMockStreamPlugin(null));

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
