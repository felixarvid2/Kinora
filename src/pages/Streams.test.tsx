import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { StreamsPage } from "./Streams";
import { usePlayer } from "@/stores/player";
import { streamCard } from "@/services/resumeArtwork";
import { backend } from "@/services/backend";
import { setMockStreamPlugin } from "@/services/mockPlugins";
import { ADDON_URL_KEY, DEFAULT_ADDON_URL } from "@/services/openStreams";
import type { BundledPlugin, PluginView } from "@/types/api";

const MANIFEST = {
  id: "org.kinora.open-streams",
  name: "Open Streams",
  version: "0.1.0",
  description: "Public-domain films from the Internet Archive.",
  types: ["movie", "series"],
  resources: ["catalog", { name: "stream", types: ["movie", "series"], idPrefixes: ["ia:"] }],
  catalogs: [
    { type: "movie", id: "movies-popular", name: "Popular Movies", extra: [{ name: "search", isRequired: false }] },
    { type: "movie", id: "movies-newest", name: "Newest Movies", extra: [{ name: "search", isRequired: false }] },
    { type: "series", id: "series-popular", name: "Popular Series", extra: [{ name: "search", isRequired: false }] },
    { type: "series", id: "series-newest", name: "Newest Series", extra: [{ name: "search", isRequired: false }] },
  ],
  idPrefixes: ["ia:"],
};

const SERIES_CATALOG = {
  metas: [
    {
      id: "ia:series",
      type: "series",
      name: "A Sample Series",
      poster: "https://archive.org/services/img/series",
      description: "A classic series.",
      releaseInfo: "2010",
    },
  ],
};

const SERIES_META = {
  meta: {
    id: "ia:series",
    type: "series",
    name: "A Sample Series",
    description: "A classic series about sample episodes.",
    releaseInfo: "2010",
    videos: [
      { id: "ia:series:1:1", title: "Home Town", season: 1, episode: 1, thumbnail: "https://example.test/episode.jpg" },
      { id: "ia:series:1:2", title: "Stopover", season: 1, episode: 2 },
    ],
    "x-kinora": { licenseUrl: "http://creativecommons.org/publicdomain/mark/1.0/", archiveUrl: "https://archive.org/details/series" },
  },
};

const SERIES_EPISODE_ONE = {
  streams: [
    {
      name: "Open Streams Torrent\n4K",
      title: "series-s01e01-4k.mkv",
      url: "http://127.0.0.1:8787/torrent/series/0",
      "x-kinora": { kind: "torrent", quality: "4K", filename: "series-s01e01-4k.mkv", size: 2147483648, container: "mkv" },
    },
    {
      name: "Open Streams Direct\n480p",
      title: "series-s01e01-480.mp4",
      url: "https://archive.org/download/series/series-s01e01-480.mp4",
      "x-kinora": { kind: "direct", quality: "480p", filename: "series-s01e01-480.mp4", size: 68512128, container: "mp4" },
    },
  ],
};

const CATALOG = {
  metas: [
    {
      id: "ia:sample",
      type: "movie",
      name: "A Sample Film",
      poster: "https://archive.org/services/img/sample",
      description: "A short description.",
      releaseInfo: "1935",
    },
  ],
};

const META = {
  meta: {
    id: "ia:sample",
    type: "movie",
    name: "A Sample Film",
    poster: "https://archive.org/services/img/sample",
    description: "The full description of the sample film.",
    releaseInfo: "1935",
    credits: "The Sample Studio",
    externalUrl: "https://archive.org/details/sample",
    "x-kinora": {
      licenseUrl: "http://creativecommons.org/publicdomain/mark/1.0/",
      collections: ["feature_films"],
      archiveUrl: "https://archive.org/details/sample",
    },
  },
};

const STREAMS = {
  streams: [
    {
      name: "Open Streams Torrent\n480p",
      title: "sample.mp4\n64.5 MB · 480p · BitTorrent · Internet Archive",
      url: "http://127.0.0.1:8787/torrent/sample/0",
      behaviorHints: { filename: "sample.mp4", videoSize: 68512128 },
      "x-kinora": { kind: "torrent", quality: "480p", filename: "sample.mp4", size: 68512128, container: "mp4" },
    },
    {
      name: "Open Streams Direct\n480p",
      title: "sample-https.mp4\n64.5 MB · 480p · HTTPS · Internet Archive",
      url: "https://archive.org/download/sample/sample-https.mp4",
      behaviorHints: { filename: "sample-https.mp4", videoSize: 68512128 },
      "x-kinora": { kind: "direct", quality: "480p", filename: "sample-https.mp4", size: 68512128, container: "mp4" },
    },
  ],
};

function json(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
}

function mockAddon(): ReturnType<typeof vi.fn> {
  const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
    const url = String(input);
    if (url === `${DEFAULT_ADDON_URL}/manifest.json`) return json(MANIFEST);
    if (url === `${DEFAULT_ADDON_URL}/sources`) return json({ sources: [] });
    if (url.includes("/catalog/movie/movies-popular/search=chaplin.json")) {
      return json({ metas: [{ id: "ia:hit", type: "movie", name: "Search Hit", releaseInfo: "1915" }] });
    }
    if (url === `${DEFAULT_ADDON_URL}/catalog/movie/movies-popular.json`) return json(CATALOG);
    if (url === `${DEFAULT_ADDON_URL}/catalog/movie/movies-newest.json`) {
      return json({ metas: [{ id: "ia:new", type: "movie", name: "Newest Sample", releaseInfo: "2023" }] });
    }
    if (url === `${DEFAULT_ADDON_URL}/catalog/series/series-popular.json`) return json(SERIES_CATALOG);
    if (url === `${DEFAULT_ADDON_URL}/catalog/series/series-newest.json`) return json(SERIES_CATALOG);
    if (url === `${DEFAULT_ADDON_URL}/meta/movie/ia%3Asample.json`) return json(META);
    if (url === `${DEFAULT_ADDON_URL}/stream/movie/ia%3Asample.json`) return json(STREAMS);
    if (url === `${DEFAULT_ADDON_URL}/meta/series/ia%3Aseries.json`) return json(SERIES_META);
    if (url === `${DEFAULT_ADDON_URL}/stream/series/ia%3Aseries%3A1%3A1.json`) return json(SERIES_EPISODE_ONE);
    return json({ error: "not found" }, 404);
  });
  vi.stubGlobal("fetch", fetchMock);
  return fetchMock;
}

function renderPage() {
  return render(
    <MemoryRouter initialEntries={["/streams"]}>
      <Routes>
        <Route path="/streams" element={<StreamsPage />} />
        <Route path="/player" element={<h1>Player page</h1>} />
      </Routes>
    </MemoryRouter>,
  );
}

beforeEach(() => {
  localStorage.clear();
  usePlayer.setState({ snapshot: null, queue: null, error: null });
});

const OPEN_STREAMS = "org.kinora.open-streams";

afterEach(async () => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  await backend.removePlugin(OPEN_STREAMS);
  setMockStreamPlugin(null);
});

const noAddon = () => vi.stubGlobal("fetch", vi.fn(async () => { throw new TypeError("connection refused"); }));

/** The offer of Open Streams when it is installed like this. */
async function installedAs(view: Partial<PluginView>, newer = false): Promise<BundledPlugin> {
  const installed = { ...(await backend.installBundledPlugin()), ...view };
  const offer = { ...(await backend.bundledPlugin()), installed, newer };
  vi.spyOn(backend, "bundledPlugin").mockResolvedValue(offer);
  return offer;
}

describe("streams page", () => {
  it("connects to the add-on and lists its films", async () => {
    mockAddon();
    renderPage();
    expect(await screen.findByRole("heading", { level: 1, name: "Streams" })).toBeInTheDocument();
    expect(await screen.findByText("A Sample Film")).toBeInTheDocument();
    expect(screen.getByText("Add-on connected at http://127.0.0.1:8787")).toBeInTheDocument();
    expect(screen.getByText("Open Streams")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Open A Sample Film" })).toBeInTheDocument();
  });

  it("searches the catalog after a pause in typing", async () => {
    const fetchMock = mockAddon();
    const user = userEvent.setup();
    renderPage();
    await screen.findByText("A Sample Film");
    await user.type(screen.getByRole("searchbox", { name: "Search open films and series" }), "chaplin");
    expect(await screen.findByRole("button", { name: "Open Search Hit" })).toBeInTheDocument();
    expect(fetchMock.mock.calls.some(([url]) => String(url).endsWith("/catalog/movie/movies-popular/search=chaplin.json"))).toBe(true);
  });

  it("switches between Movies and TV Shows and between Popular and Newest", async () => {
    const fetchMock = mockAddon();
    const user = userEvent.setup();
    renderPage();
    await screen.findByText("A Sample Film");

    const moviesTab = screen.getByRole("tab", { name: "Movies" });
    const showsTab = screen.getByRole("tab", { name: "TV Shows" });
    expect(moviesTab).toHaveAttribute("aria-selected", "true");
    expect(showsTab).toHaveAttribute("aria-selected", "false");

    await user.click(screen.getByRole("button", { name: "Newest" }));
    expect(await screen.findByRole("button", { name: "Open Newest Sample" })).toBeInTheDocument();
    expect(fetchMock.mock.calls.some(([url]) => String(url).endsWith("/catalog/movie/movies-newest.json"))).toBe(true);

    await user.click(showsTab);
    expect(await screen.findByRole("button", { name: "Open A Sample Series" })).toBeInTheDocument();
    expect(showsTab).toHaveAttribute("aria-selected", "true");
    expect(screen.getByRole("tab", { name: "Movies" })).toHaveAttribute("aria-selected", "false");
    expect(fetchMock.mock.calls.some(([url]) => String(url).endsWith("/catalog/series/series-popular.json"))).toBe(true);
    expect(screen.getByRole("searchbox", { name: "Search open films and series" })).toHaveAttribute("placeholder", "Search series");
  });

  it("shows episodes for a series, filters sources by quality and plays the chosen episode", async () => {
    mockAddon();
    const user = userEvent.setup();
    renderPage();
    await user.click(await screen.findByRole("tab", { name: "TV Shows" }));
    await user.click(await screen.findByRole("button", { name: "Open A Sample Series" }));

    expect(await screen.findByRole("heading", { level: 2, name: "A Sample Series" })).toBeInTheDocument();
    expect(await screen.findByRole("heading", { level: 2, name: "Episodes" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /S01E01 Home Town/ })).toHaveAttribute("aria-pressed", "true");
    expect(await screen.findByRole("button", { name: "Play series-s01e01-4k.mkv" })).toBeInTheDocument();

    // A quality with no source says so and offers a way back.
    await user.click(screen.getByRole("button", { name: "720p" }));
    expect(screen.queryByRole("button", { name: "Play series-s01e01-4k.mkv" })).not.toBeInTheDocument();
    expect(screen.getByRole("heading", { level: 2, name: "No 720p source for this title" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Show all qualities" }));
    expect(screen.getByRole("button", { name: "Play series-s01e01-4k.mkv" })).toBeInTheDocument();

    // Choosing 4K leaves only the 4K source.
    await user.click(screen.getByRole("button", { name: "4K" }));
    expect(screen.getByRole("button", { name: "Play series-s01e01-4k.mkv" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Play series-s01e01-480.mp4" })).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Play series-s01e01-4k.mkv" }));
    expect(await screen.findByRole("heading", { level: 1, name: "Player page" })).toBeInTheDocument();
    await waitFor(() => expect(usePlayer.getState().snapshot?.location).toBe("http://127.0.0.1:8787/torrent/series/0"));
    expect(usePlayer.getState().queue?.entries[0]?.title).toBe("A Sample Series · S01E01 · Home Town");
    expect(await streamCard("http://127.0.0.1:8787/torrent/series/0")).toEqual({
      title: "A Sample Series · S01E01 · Home Town",
      images: ["https://example.test/episode.jpg", "https://archive.org/services/img/series"],
    });
  });

  it("shows Chromecast matches and allows returning to every source", async () => {
    mockAddon();
    const user = userEvent.setup();
    renderPage();
    await user.click(await screen.findByRole("tab", { name: "TV Shows" }));
    await user.click(await screen.findByRole("button", { name: "Open A Sample Series" }));
    const filter = await screen.findByRole("button", { name: "Chromecast" });
    await user.click(filter);
    expect(filter).toHaveAttribute("aria-pressed", "true");
    expect(screen.queryByRole("button", { name: "Play series-s01e01-4k.mkv" })).toBeNull();
    expect(screen.getByRole("button", { name: "Play series-s01e01-480.mp4" })).toBeVisible();
    await user.click(screen.getByRole("button", { name: "All" }));
    expect(screen.getByRole("button", { name: "Play series-s01e01-4k.mkv" })).toBeVisible();
  });

  it("checks unknown plugin torrents only on request, then plays the matching file", async () => {
    const source = "magnet:?xt=urn:btih:" + "a".repeat(40);
    const streams = { streams: [{ url: source, title: "Movie 1080p x264", "x-kinora": { kind: "torrent", container: "torrent" } }] };
    setMockStreamPlugin({ id: OPEN_STREAMS, name: "Open Streams", version: "0.1.0", description: "" },
      `var KinoraOpenStreamsPlugin = { create: () => ({
        manifest: () => (${JSON.stringify(MANIFEST)}), catalog: async () => (${JSON.stringify(CATALOG)}),
        meta: async () => (${JSON.stringify(META)}), streams: async () => (${JSON.stringify(streams)}),
        listSources: () => ({sources: []})
      }) };`);
    const inspect = vi.spyOn(backend, "inspectStreamTorrent").mockRejectedValueOnce(new Error("timeout")).mockResolvedValue("Movie.x264.AAC.mp4");
    const open = vi.spyOn(backend, "streamPluginTorrent").mockResolvedValue({ filename: "Movie.x264.AAC.mp4", url: "http://127.0.0.1:9000/file.mp4", size: 100000 });
    const user = userEvent.setup();
    renderPage();
    await user.click(await screen.findByRole("button", { name: "Open A Sample Film" }));
    await user.click(await screen.findByRole("button", { name: "Chromecast" }));
    expect(inspect).not.toHaveBeenCalled();
    expect(screen.getByText("No likely Chromecast matches")).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Check torrent formats" }));
    expect(await screen.findByText(/Some file lists were unavailable/)).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Check torrent formats" }));
    expect(inspect).toHaveBeenCalledWith({ source, filename: "Movie 1080p x264" });
    expect(open).not.toHaveBeenCalled();
    await user.click(await screen.findByRole("button", { name: "Play Movie.x264.AAC.mp4" }));
    expect(open).toHaveBeenCalledWith({ source, filename: "Movie.x264.AAC.mp4" });
    expect(await screen.findByRole("heading", { name: "Player page" })).toBeVisible();
  });

  it("opens a film, lists torrent and HTTPS sources, and plays one", async () => {
    mockAddon();
    const user = userEvent.setup();
    renderPage();
    await user.click(await screen.findByRole("button", { name: "Open A Sample Film" }));

    expect(await screen.findByRole("heading", { level: 2, name: "A Sample Film" })).toBeInTheDocument();
    expect(await screen.findByText("The full description of the sample film.")).toBeInTheDocument();
    expect(screen.getByText("Public Domain Mark")).toBeInTheDocument();
    expect(await screen.findByRole("heading", { level: 2, name: "Sources" })).toBeInTheDocument();
    expect(screen.getByText("BitTorrent")).toBeInTheDocument();
    expect(screen.getByText("HTTPS")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Play sample.mp4" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Play sample-https.mp4" })).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Play sample.mp4" }));
    expect(await screen.findByRole("heading", { level: 1, name: "Player page" })).toBeInTheDocument();
    await waitFor(() => {
      expect(usePlayer.getState().snapshot?.location).toBe("http://127.0.0.1:8787/torrent/sample/0");
    });
    expect(usePlayer.getState().queue?.entries[0]?.title).toBe("A Sample Film");
    expect(await streamCard("http://127.0.0.1:8787/torrent/sample/0")).toEqual({
      title: "A Sample Film", images: ["https://archive.org/services/img/sample"],
    });
  });

  it("goes back from a film to the catalog without losing it", async () => {
    mockAddon();
    const user = userEvent.setup();
    renderPage();
    await user.click(await screen.findByRole("button", { name: "Open A Sample Film" }));
    await screen.findByRole("heading", { level: 2, name: "Sources" });
    await user.click(screen.getByRole("button", { name: "Back to films" }));
    expect(await screen.findByRole("button", { name: "Open A Sample Film" })).toBeInTheDocument();
  });

  it("installs Open Streams with one press, and says nothing of a terminal", async () => {
    noAddon();
    const user = userEvent.setup();
    renderPage();
    expect(await screen.findByRole("heading", { level: 2, name: "Install Open Streams" })).toBeInTheDocument();
    expect(screen.getByText(/can see your IP address/)).toBeInTheDocument();
    expect(screen.queryByText(/npm start/)).toBeNull();
    expect(screen.queryByText(/not answering/)).toBeNull();
    await user.click(screen.getByRole("button", { name: "Install" }));
    expect(await screen.findByText("Running inside Kinora · no server needed")).toBeInTheDocument();
    expect(await screen.findByRole("tab", { name: "Movies" })).toBeInTheDocument();
    expect((await backend.listPlugins()).find((p) => p.id === OPEN_STREAMS)?.granted).toEqual(["network:*"]);
  });

  it("says why the installation failed", async () => {
    noAddon();
    vi.spyOn(backend, "installBundledPlugin").mockRejectedValue(new Error("no space left"));
    const user = userEvent.setup();
    renderPage();
    await user.click(await screen.findByRole("button", { name: "Install" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("no space left");
    expect(screen.getByRole("button", { name: "Install" })).toBeEnabled();
  });

  it("says why an installed plugin does not start instead of asking for a server", async () => {
    noAddon();
    await backend.installBundledPlugin();
    setMockStreamPlugin({ id: OPEN_STREAMS, name: "Open Streams", version: "0.1.0", description: "" }, "this is not a script");
    const user = userEvent.setup();
    renderPage();
    expect(await screen.findByRole("heading", { level: 2, name: "Open Streams could not start" })).toBeInTheDocument();
    expect(screen.getByRole("alert")).toHaveTextContent(/plugin script could not be loaded/);
    await user.click(screen.getByRole("button", { name: "Install again" }));
    expect(await screen.findByText("Running inside Kinora · no server needed")).toBeInTheDocument();
  });

  it("turns on a plugin that was turned off", async () => {
    noAddon();
    await backend.installBundledPlugin();
    await backend.setPluginEnabled(OPEN_STREAMS, false);
    const install = vi.spyOn(backend, "installBundledPlugin");
    const user = userEvent.setup();
    renderPage();
    expect(await screen.findByRole("heading", { level: 2, name: "Open Streams is turned off" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Turn on" }));
    expect(await screen.findByText("Running inside Kinora · no server needed")).toBeInTheDocument();
    expect(install).not.toHaveBeenCalled();
  });

  it("offers the internet access and the update an installed plugin lacks", async () => {
    noAddon();
    await installedAs({ granted: [] });
    const { unmount } = renderPage();
    expect(await screen.findByText("It may not use the internet, so it finds nothing.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Allow internet access" })).toBeInTheDocument();
    unmount();
    await installedAs({}, true);
    renderPage();
    expect(await screen.findByRole("button", { name: "Update to 0.1.0" })).toBeInTheDocument();
  });

  it("keeps the add-on on the network, a press away", async () => {
    noAddon();
    const user = userEvent.setup();
    renderPage();
    await user.click(await screen.findByRole("button", { name: "Use an add-on on your network instead" }));
    expect(screen.getByRole("heading", { level: 2, name: "The add-on is not answering" })).toBeInTheDocument();
    expect(screen.getByText(/Could not reach the add-on at http:\/\/127\.0\.0\.1:8787/)).toBeInTheDocument();
    expect(screen.getByText(/npm start/)).toBeInTheDocument();
    expect(screen.getByRole("textbox", { name: "Add-on address" })).toHaveValue(DEFAULT_ADDON_URL);
  });

  it("shows the address at once to who has given one", async () => {
    noAddon();
    localStorage.setItem(ADDON_URL_KEY, "http://192.168.1.20:8787");
    renderPage();
    expect(await screen.findByRole("textbox", { name: "Add-on address" })).toHaveValue("http://192.168.1.20:8787");
  });

  it("adds a page, tests it and browses it as its own catalog", async () => {
    const sources: Array<Record<string, unknown>> = [];
    const customManifest = {
      ...MANIFEST,
      catalogs: [...MANIFEST.catalogs, { type: "movie", id: "custom-openfilms", name: "Open Films", extra: [{ name: "search", isRequired: false }] }],
      idPrefixes: ["ia:", "cs:"],
    };
    const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      const method = init?.method ?? "GET";
      if (url === `${DEFAULT_ADDON_URL}/manifest.json`) return json(sources.length > 0 ? customManifest : MANIFEST);
      if (url === `${DEFAULT_ADDON_URL}/sources` && method === "GET") return json({ sources });
      if (url === `${DEFAULT_ADDON_URL}/sources/preview` && method === "POST") {
        return json({
          source: { id: "openfilms", name: "Open Films", type: "movie", url: "https://pages.test/films", itemSelector: "article" },
          items: [{ id: "cs:openfilms:abc", type: "movie", name: "Scraped Film", poster: "https://pages.test/poster.jpg", releaseInfo: "1935" }],
          streams: [{ url: "https://cdn.example/film.mp4", name: "Open Films\n720p", "x-kinora": { kind: "direct", quality: "720p", filename: "film.mp4", container: "mp4", sourceName: "Open Films" } }],
        });
      }
      if (url === `${DEFAULT_ADDON_URL}/sources` && method === "POST") {
        const body = JSON.parse(String(init?.body)) as Record<string, unknown>;
        const saved = { ...body, id: "openfilms" };
        sources.push(saved);
        return json({ source: saved }, 201);
      }
      if (url === `${DEFAULT_ADDON_URL}/catalog/movie/custom-openfilms.json`) {
        return json({ metas: [{ id: "cs:openfilms:abc", type: "movie", name: "Scraped Film", poster: "https://pages.test/poster.jpg", releaseInfo: "1935" }] });
      }
      if (url === `${DEFAULT_ADDON_URL}/meta/movie/cs%3Aopenfilms%3Aabc.json`) {
        return json({
          meta: {
            id: "cs:openfilms:abc",
            type: "movie",
            name: "Scraped Film",
            poster: "https://pages.test/poster.jpg",
            description: "A page someone chose to scrape.",
            releaseInfo: "1935",
            externalUrl: "https://pages.test/film/one",
            "x-kinora": { sourceName: "Open Films", pageUrl: "https://pages.test/film/one" },
          },
        });
      }
      if (url === `${DEFAULT_ADDON_URL}/stream/movie/cs%3Aopenfilms%3Aabc.json`) {
        return json({
          streams: [
            {
              url: "https://cdn.example/film.mp4",
              name: "Open Films\n720p",
              title: "film.mp4\n720p · HTTPS · Open Films",
              behaviorHints: { filename: "film.mp4" },
              "x-kinora": { kind: "direct", quality: "720p", filename: "film.mp4", container: "mp4", sourceName: "Open Films" },
            },
          ],
        });
      }
      if (url === `${DEFAULT_ADDON_URL}/catalog/movie/movies-popular.json`) return json(CATALOG);
      return json({ error: "not found" }, 404);
    });
    vi.stubGlobal("fetch", fetchMock);
    const user = userEvent.setup();
    renderPage();
    await screen.findByText("A Sample Film");

    await user.click(screen.getByRole("button", { name: "Add page" }));
    expect(await screen.findByRole("heading", { level: 3, name: "Add a page to scrape" })).toBeInTheDocument();
    await user.type(screen.getByLabelText("Page name"), "Open Films");
    await user.type(screen.getByLabelText("Page address"), "https://pages.test/films");
    await user.type(screen.getByLabelText("Item selector"), "article");
    await user.click(screen.getByRole("button", { name: "Test page" }));
    expect(await screen.findByText("Found 1 film")).toBeInTheDocument();
    expect(screen.getByText(/Found 1 video link: film\.mp4/)).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Save page" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "Open Films" })).toBeInTheDocument());
    expect(sources).toHaveLength(1);
    expect(sources[0]).toMatchObject({ name: "Open Films", url: "https://pages.test/films", itemSelector: "article" });

    await user.click(screen.getByRole("button", { name: "Open Films" }));
    expect(await screen.findByRole("button", { name: "Open Scraped Film" })).toBeInTheDocument();
    expect(screen.getByRole("searchbox", { name: "Search this page" })).toBeInTheDocument();
    expect(fetchMock.mock.calls.some(([url]) => String(url).endsWith("/catalog/movie/custom-openfilms.json"))).toBe(true);

    await user.click(screen.getByRole("button", { name: "Open Scraped Film" }));
    expect(await screen.findByRole("heading", { level: 2, name: "Scraped Film" })).toBeInTheDocument();
    expect(await screen.findByText("Direct link from cdn.example.")).toBeInTheDocument();
    expect(screen.getAllByText("Open Films").length).toBeGreaterThan(0);
  });

  it("retries the manifest when Try again is pressed", async () => {
    let available = false;
    const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
      if (!available) throw new TypeError("connection refused");
      const url = String(input);
      if (url.endsWith("/manifest.json")) return json(MANIFEST);
      if (url.includes("/catalog/")) return json(CATALOG);
      return json({ error: "not found" }, 404);
    });
    vi.stubGlobal("fetch", fetchMock);
    const user = userEvent.setup();
    renderPage();
    await user.click(await screen.findByRole("button", { name: "Use an add-on on your network instead" }));
    available = true;
    await user.click(screen.getByRole("button", { name: "Try again" }));
    expect(await screen.findByText("A Sample Film")).toBeInTheDocument();
  });
});
