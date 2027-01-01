import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { HomePage } from "./Home";
import { PlayerPage } from "./Player";
import { streamLocation, streamResume } from "@/services/streamResume";
import { defaults, savePlayPreferences } from "@/services/playPreferences";
import { renderApp, resetStores, settleRoute } from "@/test/app";
import { goBack } from "@/lib/back";
import { startRemote } from "@/lib/remote";
import { SettingsPage } from "./Settings";
import { StreamsPage } from "./Streams";
import { playCatalogueStream, usePlayer } from "@/stores/player";
import { useToasts } from "@/stores/toasts";
import { offlineTracks } from "@/services/offlineEpisodes";
import { streamCard } from "@/services/resumeArtwork";
import { backend, PLAYER_ERROR_EVENT, PLAYER_STATE_EVENT } from "@/services/backend";
import { emit, mockCall } from "@/services/mock";
import { useSettings } from "@/stores/settings";
import { getShow, readFollows, useFollows } from "@/services/followedShows";
import { setMockStreamPlugin } from "@/services/mockPlugins";
import { ADDON_URL_KEY, DEFAULT_ADDON_URL } from "@/services/openStreams";
import type { BundledPlugin, PluginView } from "@/types/api";

// Simulate the single native play command, including its durable replay identity.
function playCloudFile(id: string, fileId: number, filename: string, size: number) {
  return async (_torrent: unknown, location: string, title: string) => {
    const opened = await mockCall<{ location: string; start: number }>("play_stream", {
      location, title, replay: { kind: "debrid", id, fileId, filename },
    });
    return { ...opened, filename, size };
  };
}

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

function pendingResult<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<T>((yes, no) => { resolve = yes; reject = no; });
  return { promise, resolve, reject };
}

function json(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
}

function mockAddon(movieSources: unknown = STREAMS, series: unknown = SERIES_META) {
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
    if (url.includes("/catalog/series/series-popular/search=")) return json(SERIES_CATALOG);
    if (url === `${DEFAULT_ADDON_URL}/catalog/series/series-popular.json`) return json(SERIES_CATALOG);
    if (url === `${DEFAULT_ADDON_URL}/catalog/series/series-newest.json`) return json(SERIES_CATALOG);
    if (url === `${DEFAULT_ADDON_URL}/meta/movie/ia%3Asample.json`) return json(META);
    if (url === `${DEFAULT_ADDON_URL}/stream/movie/ia%3Asample.json`) return json(movieSources);
    if (url === `${DEFAULT_ADDON_URL}/meta/series/ia%3Aseries.json`) return json(series);
    if (url === `${DEFAULT_ADDON_URL}/stream/series/ia%3Aseries%3A1%3A1.json`) return json(SERIES_EPISODE_ONE);
    if (url === `${DEFAULT_ADDON_URL}/stream/series/ia%3Aseries%3A1%3A2.json`) {
      return json({ streams: [
        { url: "http://127.0.0.1:8787/torrent/series/1", title: "series-s01e02-4k.mkv", "x-kinora": { kind: "torrent" } },
        { url: "https://archive.org/series-s01e02-1080p.mp4", title: "series-s01e02-1080p.mp4" },
        { url: "https://archive.org/series-s01e02-480p.mp4", title: "series-s01e02-480p.mp4" },
      ] });
    }
    return json({ error: "not found" }, 404);
  });
  vi.stubGlobal("fetch", fetchMock);
  return fetchMock;
}

function renderPage(resume?: Awaited<ReturnType<typeof streamResume>>) {
  return render(
    <MemoryRouter initialEntries={[{ pathname: "/streams", state: { resume } }]}>
      <Routes>
        <Route path="/streams" element={<main><StreamsPage /></main>} />
        <Route path="/player" element={<h1>Player page</h1>} />
      </Routes>
    </MemoryRouter>,
  );
}

// Wait for the mock plugin check and catalogue to finish mounting before
// typing. These tests exercise searches against an already open catalogue.
async function openFilmCatalog() {
  renderPage();
  await settleRoute();
  await screen.findByText("A Sample Film");
}

async function renderStreamSettings() {
  await useSettings.getState().load();
  return render(<MemoryRouter initialEntries={["/settings/streams"]}>
    <Routes><Route path="/settings/:tab" element={<SettingsPage />} /></Routes>
  </MemoryRouter>);
}

beforeEach(() => {
  localStorage.clear();
  useFollows.setState({ shows: [], pending: [], failed: [] });
  useSettings.setState({ settings: null });
  useToasts.setState({ toasts: [] });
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
  it("follows a whole show, keeps premieres out of playback and only reveals finished episodes", async () => {
    const meta = SERIES_META.meta;
    const fetch = mockAddon(STREAMS, { meta: { ...meta, videos: [
      { ...meta.videos[0], overview: "The secret in the village." },
      { ...meta.videos[1], released: "2999-05-01" },
    ] } });
    const user = userEvent.setup();
    const location = streamLocation(MANIFEST.id, meta, null);
    await useSettings.getState().load();
    const settings = useSettings.getState().settings!;
    useSettings.setState({ settings: { ...settings, interface: { ...settings.interface, hide_spoilers: true } } });
    const { container } = renderPage();
    await user.click(await screen.findByRole("tab", { name: "TV Shows" }));
    await user.click(await screen.findByRole("button", { name: "Open A Sample Series" }));
    await screen.findByRole("button", { name: "Play series-s01e01-4k.mkv" });
    expect(screen.getByText("1 episode left")).toBeVisible();
    expect(screen.getByRole("region", { name: "Upcoming" })).toHaveTextContent("Stopover");
    expect(screen.queryByRole("button", { name: /S01E02 Stopover/ })).toBeNull();
    expect(container.querySelector('img[src="https://example.test/episode.jpg"]')).toBeNull();
    expect(screen.queryByText("The secret in the village.")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Follow show" }));
    expect(getShow(location)?.episodes).toHaveLength(2);
    await user.click(screen.getByRole("button", { name: "Notify me about new episodes of A Sample Series" }));
    expect(readFollows()[0]?.notify).toBe(true);
    expect((await backend.streamActivity()).catalogue.find(c => c.location === location)?.episodes).toEqual([[1, 1]]);
    await user.click(screen.getByRole("button", { name: "Mark watched S01E01" }));
    expect(await screen.findByText("The secret in the village.")).toBeVisible();
    expect(container.querySelector('img[src="https://example.test/episode.jpg"]')).not.toBeNull();
    expect(await screen.findByText("All available episodes watched")).toBeVisible();
    expect(getShow(location)?.episodes[0]?.watched).toBe(true);
    expect(fetch.mock.calls.some(([url]) => String(url).includes("stream/series/ia%3Aseries%3A1%3A2"))).toBe(false);
    await user.click(screen.getByRole("button", { name: "Following" }));
    expect(readFollows()).toHaveLength(0);
  });

  it("plays a film from the library card in one tap without resolving a torrent", async () => {
    mockAddon();
    resetStores();
    const location = streamLocation(MANIFEST.id, META.meta, null);
    await backend.setStreamTitle({ location, title: META.meta.name, poster: null, year: null }, true);
    const peer = vi.spyOn(backend, "streamPluginTorrent");
    const direct = vi.spyOn(backend, "playStream");
    const user = userEvent.setup();
    renderApp("/movies");
    await settleRoute();
    await user.click(await screen.findByRole("button", { name: "Play A Sample Film" }));
    await waitFor(() => expect(direct).toHaveBeenCalledTimes(1));
    expect(direct.mock.calls[0]?.slice(0, 2)).toEqual([location, STREAMS.streams[1]!.url]);
    expect(peer).not.toHaveBeenCalled();
    await settleRoute();
    await screen.findByRole("slider", { name: "Seek" });
    await user.click(screen.getByRole("link", { name: "Streams" }));
    expect(direct).toHaveBeenCalledTimes(1);
  });

  it("never opens the library selection after leaving while looking for an offline copy", async () => {
    mockAddon();
    resetStores();
    const location = streamLocation(MANIFEST.id, META.meta, null);
    await backend.setStreamTitle({ location, title: META.meta.name, poster: null, year: null }, true);
    const direct = vi.spyOn(backend, "playStream");
    const user = userEvent.setup();
    renderApp("/movies");
    const play = await screen.findByRole("button", { name: "Play A Sample Film" });
    const pending = pendingResult<[]>();
    vi.spyOn(backend, "downloads").mockImplementationOnce(() => pending.promise);
    await user.click(play);
    await user.click(screen.getByRole("link", { name: "Home" }));
    await screen.findByText("Nothing in progress");
    await act(async () => pending.resolve([]));
    expect(screen.getByText("Nothing in progress")).toBeVisible();
    expect(direct).not.toHaveBeenCalled();
  });

  it("resumes a paused video without replacing the current source, tracks or clock", async () => {
    mockAddon();
    resetStores();
    const location = streamLocation(MANIFEST.id, META.meta, null);
    await backend.playStream(location, "https://example.test/film.mkv", META.meta.name);
    await backend.player({ type: "pause" });
    await backend.player({ type: "set_subtitle_track", id: 2 });
    await backend.player({ type: "seek_to", seconds: 1740 });
    usePlayer.setState({ snapshot: await backend.playerState() });
    const check = vi.spyOn(backend, "checkPlaySource");
    const reopen = vi.spyOn(backend, "playStream");
    const controls = vi.spyOn(backend, "player");
    const user = userEvent.setup();
    renderPage();
    await user.click(await screen.findByRole("button", { name: "Open A Sample Film" }));
    await user.click(await screen.findByRole("button", { name: "Resume" }));
    await screen.findByText("Player page");
    expect(controls.mock.calls).toEqual([[{ type: "play" }]]);
    expect(check).not.toHaveBeenCalled();
    expect(reopen).not.toHaveBeenCalled();
    expect((await backend.playerState())?.position).toBeGreaterThanOrEqual(1740);
    expect((await backend.playerState())?.subtitleTrack).toBe(2);
  });

  it("tries another HTTPS file only when opening a source fails before queue acceptance", async () => {
    const second = { title: "Alt.720p.mp4", url: "https://archive.org/alt.mp4" };
    mockAddon({ streams: [...STREAMS.streams, second] });
    const check = vi.spyOn(backend, "checkPlaySource").mockRejectedValueOnce(new Error("addon_source"));
    const direct = vi.spyOn(backend, "playStream");
    const user = userEvent.setup();
    renderPage();
    await user.click(await screen.findByRole("button", { name: "Open A Sample Film" }));
    const play = await screen.findByRole("button", { name: "Play now" });
    await waitFor(() => expect(play).toBeEnabled());
    await user.click(play);
    await screen.findByText("Player page");
    expect(check.mock.calls.map(([url]) => url)).toEqual([STREAMS.streams[1]!.url, second.url]);
    expect(direct).toHaveBeenCalledTimes(1);
    expect(direct.mock.calls[0]?.[1]).toBe(second.url);
  });

  it.each(["cancel", "leave"])("does not start or switch after %s while checking a source", async action => {
    mockAddon({ streams: [...STREAMS.streams, { url: "https://archive.org/alt.mp4" }] });
    const gate = pendingResult<void>();
    const check = vi.spyOn(backend, "checkPlaySource").mockImplementation(() => gate.promise);
    const direct = vi.spyOn(backend, "playStream");
    const user = userEvent.setup();
    const page = renderPage();
    await user.click(await screen.findByRole("button", { name: "Open A Sample Film" }));
    const play = await screen.findByRole("button", { name: "Play now" });
    await waitFor(() => expect(play).toBeEnabled());
    await user.click(play);
    await screen.findByRole("dialog");
    if (action === "cancel") await user.click(screen.getByRole("button", { name: "Cancel" }));
    else page.unmount();
    await act(async () => {
      if (action === "cancel") gate.resolve();
      else gate.reject(new Error("addon_source"));
    });
    expect(check).toHaveBeenCalledTimes(1);
    expect(direct).not.toHaveBeenCalled();
  });

  it("keeps all manual choices when no automatic source meets the limits", async () => {
    mockAddon();
    savePlayPreferences({ ...defaults, delivery: "cloudOnly" });
    const direct = vi.spyOn(backend, "playStream");
    const check = vi.spyOn(backend, "checkPlaySource");
    const user = userEvent.setup();
    renderPage();
    await user.click(await screen.findByRole("button", { name: "Open A Sample Film" }));
    await screen.findByText("Choose a source manually to play this title.");
    expect(screen.queryByRole("button", { name: "Play now" })).toBeNull();
    await user.click(screen.getByRole("button", { name: "Choose source" }));
    await user.click(screen.getByRole("button", { name: "Play sample-https.mp4" }));
    await screen.findByText("Player page");
    expect(check).not.toHaveBeenCalled();
    expect(direct).toHaveBeenCalledTimes(1);
  });

  it("connects to the add-on and lists its films", async () => {
    mockAddon();
    renderPage();
    expect(await screen.findByRole("heading", { level: 1, name: "Streams" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Real-Debrid" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Stremio add-ons" })).toBeNull();
    expect(await screen.findByText("A Sample Film")).toBeInTheDocument();
    expect(screen.getByText("Add-on connected at http://127.0.0.1:8787")).toBeInTheDocument();
    expect(screen.getByText("Open Streams")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Open A Sample Film" })).toBeInTheDocument();
  });

  it("searches films and series from the top bar and opens the series detail", async () => {
    resetStores();
    mockAddon();
    const user = userEvent.setup();
    renderApp("/");
    await user.type(await screen.findByRole("searchbox", { name: "Search all libraries" }), "chaplin");
    await screen.findByRole("button", { name: "Open Search Hit" });
    expect(screen.getByText("Streams · Movies")).toBeVisible();
    expect(screen.getByText("Streams · TV shows")).toBeVisible();
    await user.click(await screen.findByRole("button", { name: "Open A Sample Series" }));
    expect(await screen.findByText("Home Town")).toBeVisible();
  });

  it("shows Cinemeta before the Archive finishes and ignores an obsolete response", async () => {
    resetStores();
    const manifest = { ...MANIFEST, catalogs: [...MANIFEST.catalogs, { type: "movie", id: "cinema-movies", name: "Cinema" }] };
    setMockStreamPlugin({ id: OPEN_STREAMS, name: "Open Streams", version: "0.1.0", description: "" },
      `var KinoraOpenStreamsPlugin = { create: (host) => ({
        manifest: () => (${JSON.stringify(manifest)}),
        catalog: async (type, id, query) => {
          if (type !== "movie") return { metas: [] };
          await host.fetch("https://v3-cinemeta.strem.io/catalog/movie/top/search=" + query);
          const metas = [{ id: "tt1234567", type, name: "Fast " + query }];
          if (id === "movies-popular") {
            await host.fetch("https://archive.org/" + query);
            metas.push({ id: "ia:a", type, name: "Archive " + query });
          }
          return { metas };
        }
      }) };`);
    const response = { status: 200, url: "", contentType: null, body: "" };
    let finish!: () => void;
    const fetch = vi.spyOn(backend, "streamPluginFetch").mockImplementation(async (_, { url }) => {
      if (url === "https://archive.org/early") await new Promise<void>((resolve) => { finish = resolve; });
      return response;
    });
    const user = userEvent.setup();
    renderApp("/search?q=early");
    await settleRoute();
    expect(await screen.findByRole("button", { name: "Open Fast early" })).toBeVisible();
    expect(screen.queryByRole("button", { name: "Open Archive early" })).toBeNull();
    expect(fetch.mock.calls.filter(([, r]) => r.url.includes("cinemeta"))).toHaveLength(1);
    const input = screen.getByRole("searchbox", { name: "Search all libraries" });
    await user.clear(input);
    await user.type(input, "later");
    expect(await screen.findByRole("button", { name: "Open Archive later" })).toBeVisible();
    await act(async () => finish());
    expect(screen.queryByRole("button", { name: "Open Archive early" })).toBeNull();
    expect(screen.getByRole("button", { name: "Open Fast later" })).toBeVisible();
  });

  it("lets a TV remote pass both searches and opens the keyboard only on OK", async () => {
    window.__KINORA_TV__ = true;
    const stop = startRemote();
    try {
      mockAddon();
      const user = userEvent.setup();
      await openFilmCatalog();
      const combined = "Search movies and TV shows";
      const tab = screen.getByRole("tab", { name: "Movies" });
      const search = (name: string) => screen.getByRole("button", { name });
      // jsdom has no layout. Put the two searches above and below the tab.
      vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
        const label = this.getAttribute("aria-label");
        if (label === combined) return new DOMRect(0, 0, 300, 40);
        if (this === tab) return new DOMRect(0, 60, 300, 40);
        if (label === "Search films") return new DOMRect(0, 120, 300, 40);
        return new DOMRect();
      });
      tab.focus();
      await user.keyboard("{ArrowUp}");
      expect(search(combined)).toHaveFocus();
      await user.keyboard("{ArrowDown}{ArrowDown}");
      expect(search("Search films")).toHaveFocus();
      expect(screen.queryByRole("searchbox")).toBeNull();

      await user.keyboard("{Enter}chaplin");
      expect(screen.getByRole("searchbox", { name: "Search films" })).toHaveFocus();
      act(() => { window.dispatchEvent(new Event("kinora:keyboard-hidden")); });
      expect(search("Search films")).toHaveFocus();
      expect(search("Search films")).toHaveTextContent("chaplin");
      await user.keyboard("{ArrowUp}{ArrowUp}{Enter}chaplin");
      expect(screen.getByRole("searchbox", { name: combined })).toHaveFocus();
      act(() => { expect(goBack()).toBe(true); });
      expect(search(combined)).toHaveFocus();
      expect(search(combined)).toHaveTextContent("chaplin");
      expect(screen.queryByRole("searchbox")).toBeNull();
      act(() => { expect(goBack()).toBe(true); });
      expect(search("Search films")).toHaveTextContent("chaplin");

      await user.click(search("Search films"));
      expect(screen.getByRole("searchbox")).toHaveValue("chaplin");
      await user.keyboard("{ArrowUp}");
      expect(tab).toHaveFocus();
      expect(screen.queryByRole("searchbox")).toBeNull();
    } finally {
      stop();
      delete window.__KINORA_TV__;
    }
  });

  it("searches both catalogues above the tabs and returns to the same result from a series", async () => {
    const fetch = mockAddon();
    const user = userEvent.setup();
    await openFilmCatalog();
    const both = screen.getByRole("searchbox", { name: "Search movies and TV shows" });
    const tabs = screen.getByRole("tablist", { name: "Browse" });
    expect(both.compareDocumentPosition(tabs) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    await user.type(both, "chaplin");
    await screen.findByRole("button", { name: "Open Search Hit" });
    const series = await screen.findByRole("button", { name: "Open A Sample Series" });
    expect(screen.getByText("Streams · Movies")).toBeVisible();
    expect(screen.getByText("Streams · TV shows")).toBeVisible();
    expect(screen.queryByRole("button", { name: "Open A Sample Film" })).toBeNull();
    const main = screen.getByRole("main");
    main.scrollTop = 320;
    await user.click(series);
    expect(await screen.findByText("Home Town")).toBeVisible();
    act(() => { expect(goBack()).toBe(true); });
    expect(series).toHaveFocus();
    expect(main.scrollTop).toBe(320);
    expect(both).toHaveValue("chaplin");
    expect(fetch.mock.calls.filter(([url]) => String(url).includes("search=chaplin"))).toHaveLength(2);
    expect(fetch.mock.calls.filter(([url]) => String(url).endsWith("manifest.json"))).toHaveLength(1);
    act(() => { expect(goBack()).toBe(true); });
    expect(both).toHaveValue("");
    expect(screen.getByRole("button", { name: "Open A Sample Film" })).toBeVisible();
  });

  it("keeps the tab search separate and restores it when the combined search is cleared", async () => {
    const fetch = mockAddon();
    const user = userEvent.setup();
    await openFilmCatalog();
    await user.type(screen.getByRole("searchbox", { name: "Search films" }), "chaplin");
    await screen.findByRole("button", { name: "Open Search Hit" });
    expect(fetch.mock.calls.some(([url]) => String(url).includes("/catalog/series/"))).toBe(false);
    const both = screen.getByRole("searchbox", { name: "Search movies and TV shows" });
    await user.type(both, "sample");
    expect(await screen.findByRole("button", { name: "Open A Sample Series" })).toBeVisible();
    expect(screen.getByText("Some Streams results are unavailable.")).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Clear search" }));
    expect(screen.getByRole("searchbox", { name: "Search films" })).toHaveValue("chaplin");
    expect(screen.getByRole("button", { name: "Open Search Hit" })).toBeVisible();
    await user.type(both, "chaplin");
    await user.click(screen.getByRole("tab", { name: "TV Shows" }));
    expect(both).toHaveValue("");
    fetch.mockClear();
    await user.type(screen.getByRole("searchbox", { name: "Search series" }), "sample");
    await waitFor(() => expect(fetch.mock.calls.some(([url]) => String(url).includes("series-popular/search=sample"))).toBe(true));
    expect(fetch.mock.calls.some(([url]) => String(url).includes("/catalog/movie/"))).toBe(false);
  });

  it("searches the catalog after a pause in typing", async () => {
    const fetchMock = mockAddon();
    const user = userEvent.setup();
    await openFilmCatalog();
    await user.type(screen.getByRole("searchbox", { name: "Search films" }), "chaplin");
    expect(await screen.findByRole("button", { name: "Open Search Hit" })).toBeInTheDocument();
    expect(fetchMock.mock.calls.some(([url]) => String(url).endsWith("/catalog/movie/movies-popular/search=chaplin.json"))).toBe(true);
  });

  it("saves the combined Streams layout without tabs and restores the default tabs", async () => {
    resetStores();
    mockAddon();
    const user = userEvent.setup();
    const label = "Separate tabs in Streams";
    const settings = renderApp("/settings/interface");
    const toggle = await screen.findByRole("switch", { name: label });
    expect(toggle).toBeChecked();
    await user.click(toggle);
    await waitFor(() => expect(toggle).not.toBeChecked());
    settings.unmount();
    resetStores();
    const browse = renderApp("/streams");
    await screen.findByRole("button", { name: "Open A Sample Film" });
    const series = await screen.findByRole("button", { name: "Open A Sample Series" });
    expect(screen.queryByRole("tablist")).toBeNull();
    expect(screen.queryByRole("combobox", { name: "Spoken language" })).toBeNull();
    expect(screen.queryByRole("searchbox", { name: "Search films" })).toBeNull();
    await user.click(series);
    expect(await screen.findByText("Home Town")).toBeVisible();
    act(() => { expect(goBack()).toBe(true); });
    expect(series).toHaveFocus();
    await user.type(screen.getByRole("searchbox", { name: "Search movies, TV shows and anime" }), "chaplin");
    expect(await screen.findByRole("button", { name: "Open Search Hit" })).toBeVisible();
    expect(await screen.findByRole("button", { name: "Open A Sample Series" })).toBeVisible();
    expect(screen.queryByText("Streams · TV shows")).toBeNull();
    browse.unmount();
    const again = renderApp("/settings/interface");
    const saved = await screen.findByRole("switch", { name: label });
    expect(saved).not.toBeChecked();
    await user.click(saved);
    await waitFor(() => expect(saved).toBeChecked());
    again.unmount();
    resetStores();
    renderApp("/streams");
    await screen.findByRole("tab", { name: "Movies" });
    expect(screen.getAllByRole("tab").map((tab) => tab.textContent)).toEqual(["Movies", "TV Shows", "Anime"]);
  });

  it("keeps independent cursors and IDs when mixing movie and series pages", async () => {
    const settings = await backend.getSettings();
    useSettings.setState({ settings: { ...settings, interface: { ...settings.interface, separate_stream_tabs: false } } });
    const fetch = mockAddon();
    const standard = fetch.getMockImplementation()!;
    fetch.mockImplementation(async (input: RequestInfo | URL) => {
      const url = String(input);
      if (url.endsWith("series-popular.json")) return json({ metas: Array.from({ length: 24 }, (_, i) =>
        ({ id: i ? "s" + i : "ia:sample", type: "series", name: "Series " + i })) });
      if (url.endsWith("series-popular/skip=24.json")) return json(SERIES_CATALOG);
      return standard(input);
    });
    const user = userEvent.setup();
    renderPage();
    await user.click(await screen.findByRole("button", { name: "Show more" }));
    expect(await screen.findByRole("button", { name: "Open A Sample Series" })).toBeVisible();
    expect(screen.getByRole("button", { name: "Open A Sample Film" })).toBeVisible();
    expect(screen.getByRole("button", { name: "Open Series 0" })).toBeVisible();
    expect(fetch.mock.calls.filter(([url]) => String(url).includes("movies-popular"))).toHaveLength(1);
    expect(screen.queryByRole("button", { name: "Show more" })).toBeNull();
  });

  it("keeps the Family genre available in the regular movie and series tabs", async () => {
    const fetch = mockAddon();
    const standard = fetch.getMockImplementation()!;
    fetch.mockImplementation(async input => {
      const url = String(input);
      if (url.endsWith("/manifest.json")) return json({
        ...MANIFEST, catalogs: MANIFEST.catalogs.map(c => ({ ...c, extra: [{ name: "genre", options: ["Family"] }] })),
      });
      if (url.endsWith("movies-popular/genre=Family.json")) return json({ metas: [{ ...CATALOG.metas[0], name: "Family film" }] });
      if (url.endsWith("series-popular/genre=Family.json")) return json({ metas: [{ ...SERIES_CATALOG.metas[0], name: "Family series" }] });
      return standard(input);
    });
    const user = userEvent.setup();
    await openFilmCatalog();
    expect(screen.queryByRole("tab", { name: "Kids" })).toBeNull();
    expect(screen.queryByRole("combobox", { name: "Spoken language" })).toBeNull();
    await user.selectOptions(screen.getByRole("combobox", { name: "Genre" }), "Family");
    expect(await screen.findByText("Family film")).toBeVisible();
    await user.click(screen.getByRole("tab", { name: "TV Shows" }));
    await user.selectOptions(screen.getByRole("combobox", { name: "Genre" }), "Family");
    expect(await screen.findByText("Family series")).toBeVisible();
  });

  function mockAnimePlugin() {
    setMockStreamPlugin({ id: OPEN_STREAMS, name: "Open Streams", version: "0.2.3", description: "" },
      `var KinoraOpenStreamsPlugin = { create: () => ({
        manifest: () => (${JSON.stringify(MANIFEST)}),
        catalog: async (type, id, search) => search ? {metas: []} :
          type === "movie" ? (${JSON.stringify(CATALOG)}) : (${JSON.stringify(SERIES_CATALOG)}),
        meta: async (type, id) => ({meta: { type, id, name: type === "movie" ? "Anime Film" : "Anime Show",
          videos: type === "movie" ? [] : [{id: id + ":1:1", season: 1, episode: 1, title: "First episode"}] }}),
        streams: async () => (${JSON.stringify(STREAMS)}), listSources: () => ({sources: []})
      }) };`);
    return vi.spyOn(backend, "streamPluginFetch").mockImplementation(async (_, { url }) => {
      const movie = url.includes("/movie/");
      return { status: 200, url, contentType: "application/json", body: JSON.stringify({ metas: [
        { id: movie ? "tt1234567" : "tt7654321", name: movie ? "Anime Film" : "Anime Show" },
      ] }) };
    });
  }

  it("merges anime films and shows into the same grid when browsing and searching", async () => {
    resetStores();
    const settings = await backend.getSettings();
    useSettings.setState({ settings: { ...settings, interface: { ...settings.interface, separate_stream_tabs: false } } });
    const fetch = mockAnimePlugin();
    const user = userEvent.setup();
    renderPage();
    for (const name of ["A Sample Film", "A Sample Series", "Anime Film", "Anime Show"]) {
      expect(await screen.findByRole("button", { name: "Open " + name })).toBeVisible();
    }
    expect(screen.getByRole("list", { name: "Movies, TV shows and anime" }).children).toHaveLength(4);
    expect(screen.queryByRole("tab")).toBeNull();
    await user.type(screen.getByRole("searchbox", { name: "Search movies, TV shows and anime" }), "anime");
    expect(await screen.findByRole("button", { name: "Open Anime Film" })).toBeVisible();
    expect(screen.getByRole("list", { name: "Movies, TV shows and anime" }).children).toHaveLength(2);
    await user.click(screen.getByRole("button", { name: "Open Anime Show" }));
    expect(await screen.findByText("First episode")).toBeVisible();
    expect(fetch).toHaveBeenCalledTimes(2);
  });

  it("opens anime films and series through the installed plugin and filters without leaking unrelated results", async () => {
    resetStores();
    const fetch = mockAnimePlugin();
    const user = userEvent.setup();
    renderPage();
    await screen.findByRole("button", { name: "Open A Sample Film" });
    expect(fetch).not.toHaveBeenCalled();
    await user.click(screen.getByRole("tab", { name: "Anime" }));
    await screen.findByRole("button", { name: "Open Anime Show" });
    expect(screen.queryByRole("button", { name: "Open A Sample Film" })).toBeNull();
    const filter = screen.getByRole("searchbox", { name: "Filter loaded anime" });
    await user.type(filter, "show");
    await waitFor(() => expect(screen.queryByRole("button", { name: "Open Anime Film" })).toBeNull());
    await user.click(screen.getByRole("button", { name: "Open Anime Show" }));
    expect(await screen.findByText("First episode")).toBeVisible();
    act(() => { expect(goBack()).toBe(true); });
    expect(filter).toHaveValue("show");
    await user.clear(filter);
    await user.click(await screen.findByRole("button", { name: "Open Anime Film" }));
    expect(await screen.findByRole("button", { name: "Play sample.mp4" })).toBeVisible();
    expect(fetch.mock.calls.map(([, { url }]) => url)).toEqual([
      "https://v3-cinemeta.strem.io/catalog/movie/top/genre=Anime.json",
      "https://v3-cinemeta.strem.io/catalog/series/top/genre=Anime.json",
    ]);
  });

  it("switches between Movies and TV Shows and between Popular and Newest", async () => {
    const fetchMock = mockAddon();
    const user = userEvent.setup();
    await openFilmCatalog();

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
    expect(screen.getByRole("searchbox", { name: "Search series" })).toHaveAttribute("placeholder", "Search series");
  });

  it("renders sources in batches but filters the entire list before paging", async () => {
    mockAddon({ streams: Array.from({ length: 35 }, (_, i) => ({
      url: `https://archive.org/download/sample/source-${i}.mp4`,
      title: `source-${i}.mp4`,
      "x-kinora": { kind: "direct", filename: `source-${i}.mp4`, quality: i === 34 ? "4K" : "1080p" },
    })) });
    let scrollToEnd: () => void;
    vi.stubGlobal("IntersectionObserver", class {
      constructor(notify: (entries: { isIntersecting: boolean }[]) => void) {
        scrollToEnd = () => notify([{ isIntersecting: true }]);
      }
      observe() {}
      disconnect() {}
    });
    const user = userEvent.setup();
    renderPage();
    await user.click(await screen.findByRole("button", { name: "Open A Sample Film" }));
    await screen.findByText("source-0.mp4");
    expect(screen.queryByText("source-16.mp4")).toBeNull();
    act(() => scrollToEnd());
    expect(screen.getByText("source-16.mp4")).toBeVisible();
    expect(screen.queryByText("source-34.mp4")).toBeNull();
    await user.click(screen.getByRole("button", { name: "4K" }));
    expect(screen.getByText("source-34.mp4")).toBeVisible();
    expect(screen.queryByText("source-0.mp4")).toBeNull();
    await user.click(screen.getByRole("button", { name: "All" }));
    expect(screen.queryByText("source-16.mp4")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Load more" }));
    expect(screen.getByText("source-16.mp4")).toBeVisible();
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
    await waitFor(() => expect(usePlayer.getState().snapshot?.location).toBe("kinora-stream://v1/org.kinora.open-streams/series/ia%3Aseries/1/1"));
    expect(usePlayer.getState().queue?.entries[0]?.title).toBe("A Sample Series · S01E01 · Home Town");
    expect(await streamCard("kinora-stream://v1/org.kinora.open-streams/series/ia%3Aseries/1/1")).toEqual({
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
    expect(open).toHaveBeenCalledWith({ source, filename: "Movie.x264.AAC.mp4" }, expect.any(String));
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
      expect(usePlayer.getState().snapshot?.location).toBe("kinora-stream://v1/org.kinora.open-streams/movie/ia%3Asample");
    });
    expect(usePlayer.getState().queue?.entries[0]?.title).toBe("A Sample Film");
    expect(await streamCard("kinora-stream://v1/org.kinora.open-streams/movie/ia%3Asample")).toEqual({
      title: "A Sample Film", images: ["https://archive.org/services/img/sample"],
    });
  });

  it("adds a partially watched film to Movies automatically and drops it when finished", async () => {
    mockAddon();
    resetStores();
    const user = userEvent.setup();
    const page = renderPage();
    await user.click(await screen.findByRole("button", { name: "Open A Sample Film" }));
    await user.click(await screen.findByRole("button", { name: "Play sample-https.mp4" }));
    await screen.findByText("Player page");
    page.unmount();
    await backend.player({ type: "seek_to", seconds: 1740 });
    await backend.player({ type: "stop" });
    resetStores();
    renderApp("/movies");
    const film = await screen.findByRole("button", { name: "Open A Sample Film" });
    expect(film).toHaveTextContent("29:00 of 1:37:12");
    expect(await backend.streamTitles()).toEqual([]);
    await act(async () => {
      await backend.playStream(streamLocation(MANIFEST.id, META.meta, null), "https://archive.org/new.mp4", "A Sample Film");
      await backend.player({ type: "seek_to", seconds: 5600 });
      await backend.player({ type: "stop" });
    });
    await screen.findByText("No movie library yet");
  });

  it.each([false, true])("groups episodes in TV Shows and retains a finished series only when saved (%s)", async (pin) => {
    mockAddon();
    resetStores();
    const user = userEvent.setup();
    const page = renderPage();
    await user.click(await screen.findByRole("tab", { name: "TV Shows" }));
    await user.click(await screen.findByRole("button", { name: "Open A Sample Series" }));
    await user.click(await screen.findByRole("button", { name: "Play series-s01e01-480.mp4" }));
    await screen.findByText("Player page");
    page.unmount();
    await backend.player({ type: "seek_to", seconds: 5600 });
    await backend.player({ type: "stop" });
    resetStores();
    const tv = renderApp("/tv");
    const open = await screen.findByRole("button", { name: "Open A Sample Series" });
    expect(open).toHaveTextContent("1 of 2 episodes watched");
    expect(open).toHaveTextContent("S01E02");
    if (pin) {
      await user.click(await screen.findByRole("button", { name: "Save entire series A Sample Series to TV Shows" }));
      await waitFor(() => expect(screen.queryByRole("button", { name: /Save entire series/ })).toBeNull());
      expect(await backend.streamTitles()).toHaveLength(1);
      expect(await backend.savedStreams()).toHaveLength(0);
    }
    await user.click(open);
    expect(await screen.findByRole("button", { name: /S01E02 Stopover/ })).toHaveAttribute("aria-pressed", "true");
    tv.unmount();
    const second = streamLocation(MANIFEST.id, SERIES_META.meta, { season: 1, episode: 2 });
    await backend.playStream(second, "https://archive.org/two.mp4", "Another encode");
    await backend.player({ type: "seek_to", seconds: 1740 });
    await backend.player({ type: "stop" });
    resetStores();
    renderApp("/tv");
    const cards = await screen.findAllByRole("button", { name: "Open A Sample Series" });
    expect(cards).toHaveLength(1);
    expect(cards[0]).toHaveTextContent("S01E02 · 29:00 of 1:37:12");
    await act(async () => {
      await backend.playStream(second, "https://archive.org/two.mp4", "Another encode");
      await backend.player({ type: "seek_to", seconds: 5600 });
      await backend.player({ type: "stop" });
    });
    await screen.findByText(pin ? "2 of 2 episodes watched" : "No TV library yet");
  });

  it("marks a season, reopens one episode and starts that episode from TV Shows", async () => {
    mockAddon();
    resetStores();
    const user = userEvent.setup();
    const page = renderPage();
    await user.click(await screen.findByRole("tab", { name: "TV Shows" }));
    await user.click(await screen.findByRole("button", { name: "Open A Sample Series" }));
    await user.click(await screen.findByRole("button", { name: "Save series to TV Shows" }));
    await screen.findByRole("button", { name: "Remove from TV Shows" });
    await user.click(await screen.findByRole("button", { name: "Mark season watched" }));
    await screen.findByRole("button", { name: "Mark season unwatched" });
    await user.click(await screen.findByRole("button", { name: "Mark unwatched S01E01" }));
    await screen.findByRole("button", { name: "Mark watched S01E01" });
    page.unmount();
    renderApp("/tv");
    await screen.findByText("1 of 2 episodes watched");
    await user.click(await screen.findByRole("button", { name: "Play next episode" }));
    await waitFor(() => expect(usePlayer.getState().snapshot?.location).toBe(
      streamLocation(MANIFEST.id, SERIES_META.meta, { season: 1, episode: 1 })));
  });

  it("links a whole series to TV Shows and restores its episode list and progress", async () => {
    mockAddon();
    resetStores();
    const user = userEvent.setup();
    const first = streamLocation(MANIFEST.id, SERIES_META.meta, { season: 1, episode: 1 });
    const second = streamLocation(MANIFEST.id, SERIES_META.meta, { season: 1, episode: 2 });
    await backend.playStream(first, "https://archive.org/one.mp4", "One");
    await backend.player({ type: "seek_to", seconds: 5600 });
    await backend.player({ type: "stop" });
    await backend.playStream(second, "https://archive.org/two.mp4", "Two");
    await backend.player({ type: "seek_to", seconds: 1740 });
    await backend.player({ type: "stop" });
    const play = vi.spyOn(backend, "playStream");
    const page = renderPage();
    await user.click(await screen.findByRole("tab", { name: "TV Shows" }));
    await user.click(await screen.findByRole("button", { name: "Open A Sample Series" }));
    await user.click(await screen.findByRole("button", { name: /S01E02 Stopover/ }));
    await user.click(await screen.findByRole("button", { name: "Save series to TV Shows" }));
    await screen.findByRole("button", { name: "Remove from TV Shows" });
    expect(await backend.savedStreams()).toEqual([]);
    expect(await backend.streamTitles()).toEqual([expect.objectContaining({
      location: streamLocation(MANIFEST.id, SERIES_META.meta, null), title: "A Sample Series",
      poster: SERIES_CATALOG.metas[0]!.poster,
    })]);
    page.unmount();
    const movies = renderApp("/movies");
    await screen.findByText("No movie library yet");
    expect(screen.queryByText("From Streams")).toBeNull();
    movies.unmount();
    renderApp("/tv");
    await user.click(await screen.findByRole("button", { name: "Open A Sample Series" }));
    await screen.findByRole("heading", { name: "Episodes" });
    expect(await screen.findByRole("button", { name: /S01E01 Home Town Watched/ })).toBeVisible();
    const episode = await screen.findByRole("button", { name: /S01E02 Stopover 29:00 of 1:37:12/ });
    expect(episode).not.toHaveAccessibleName(/Watched/);
    expect(screen.queryByText("Choose another source")).toBeNull();
    expect(play).not.toHaveBeenCalled();
    act(() => { expect(goBack()).toBe(true); });
    await screen.findByRole("heading", { name: "TV Shows" });
    await user.click(await screen.findByRole("button", { name: "Open A Sample Series" }));
    await user.click(await screen.findByRole("button", { name: "Remove from TV Shows" }));
    await screen.findByRole("button", { name: "Save series to TV Shows" });
    expect(await backend.streamTitles()).toEqual([]);
    expect((await backend.playbackPosition(second))?.positionMs).toBe(1740000);
  });

  it("returns from the Android player to the active episode in one step", async () => {
    mockAddon();
    resetStores();
    vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Mozilla/5.0 (Linux; Android 14)");
    const user = userEvent.setup();
    await backend.setStreamTitle({
      location: streamLocation(MANIFEST.id, SERIES_META.meta, null),
      title: SERIES_META.meta.name, year: 2010, poster: null,
    }, true);
    renderApp("/tv");
    await settleRoute();
    await user.click(await screen.findByRole("button", { name: "Open A Sample Series" }));
    await settleRoute();
    await user.click(await screen.findByRole("button", { name: /S01E02 Stopover/ }));
    await user.click(await screen.findByRole("button", { name: "Play series-s01e02-480p.mp4" }));
    await settleRoute();
    await screen.findByRole("slider", { name: "Seek" });
    await user.click(await screen.findByRole("button", { name: "Back" }));
    await settleRoute();
    expect(await screen.findByRole("button", { name: /S01E02 Stopover/ })).toHaveAttribute("aria-pressed", "true");
    act(() => { expect(goBack()).toBe(true); });
    await screen.findByRole("heading", { name: "TV Shows" });
  });

  it("opens a linked film at the details, independent of the preferred source", async () => {
    mockAddon();
    resetStores();
    const user = userEvent.setup();
    const play = vi.spyOn(backend, "playStream");
    const page = renderPage();
    await user.click(await screen.findByRole("button", { name: "Open A Sample Film" }));
    await user.click(await screen.findByRole("button", { name: "Save to Movies" }));
    await screen.findByRole("button", { name: "Remove from Movies" });
    await user.click(await screen.findByRole("button", { name: "Save sample-https.mp4 to library" }));
    page.unmount();
    renderApp("/movies");
    await user.click(await screen.findByRole("button", { name: "Open A Sample Film" }));
    await screen.findByRole("heading", { name: "A Sample Film" });
    await screen.findByRole("heading", { name: "Sources" });
    expect(screen.queryByText("Choose another source")).toBeNull();
    expect(play).not.toHaveBeenCalled();
    await user.click(await screen.findByRole("button", { name: "Remove from Movies" }));
    expect(await backend.streamTitles()).toHaveLength(0);
    expect(await backend.savedStreams()).toHaveLength(1);
  });

  it("updates the episode row while playing and after completing playback on another screen", async () => {
    mockAddon();
    resetStores();
    const user = userEvent.setup();
    renderApp("/streams");
    await user.click(await screen.findByRole("tab", { name: "TV Shows" }));
    await user.click(await screen.findByRole("button", { name: "Open A Sample Series" }));
    await screen.findByRole("button", { name: /S01E01 Home Town/ });
    await act(async () => {
      await backend.playStream(streamLocation(MANIFEST.id, SERIES_META.meta, {season:1, episode:1}), "https://archive.org/one.mp4", "One");
      await backend.player({ type: "pause" });
      await backend.player({ type: "seek_to", seconds: 715 });
    });
    await screen.findByText("11:55 of 1:37:12");
    await act(async () => {
      await backend.player({ type: "seek_to", seconds: 5600 });
      await backend.player({ type: "stop" });
    });
    await screen.findByRole("button", { name: /S01E01 Home Town Watched/ });
    expect(screen.queryByText("11:55 of 1:37:12")).toBeNull();
  });

  it("saves a film without playing it, replaces its source and plays from Movies with no local folders", async () => {
    mockAddon();
    resetStores();
    const user = userEvent.setup();
    const play = vi.spyOn(backend, "playStream");
    const page = renderPage();
    await user.click(await screen.findByRole("button", { name: "Open A Sample Film" }));
    await user.click(await screen.findByRole("button", { name: "Save sample.mp4 to library" }));
    expect(await screen.findByRole("button", { name: "Remove sample.mp4 from library" })).toHaveAttribute("aria-pressed", "true");
    expect((await backend.savedStreams())[0]?.source).toBeNull();
    await user.click(screen.getByRole("button", { name: "Save sample-https.mp4 to library" }));
    await screen.findByRole("button", { name: "Remove sample-https.mp4 from library" });
    const location = streamLocation(MANIFEST.id, META.meta, null);
    expect(await backend.savedStreams()).toEqual([expect.objectContaining({
      location, title: "A Sample Film", kind: "direct", source: STREAMS.streams[1]!.url, year: 1935,
    })]);
    expect(play).not.toHaveBeenCalled();
    page.unmount();
    renderApp("/movies");
    const film = await screen.findByRole("button", { name: "Play A Sample Film" });
    expect(screen.queryByText("No movie library yet")).toBeNull();
    await user.click(film);
    await waitFor(() => expect(play).toHaveBeenCalledWith(location, STREAMS.streams[1]!.url, "A Sample Film", undefined, { kind: "direct", url: STREAMS.streams[1]!.url }, false));
  });

  it("downloads HTTPS to Movies, resumes offline at 29:00 and keeps the bookmark when the copy is removed", async () => {
    mockAddon();
    resetStores();
    const user = userEvent.setup();
    const location = streamLocation(MANIFEST.id, META.meta, null);
    await backend.playStream(location, STREAMS.streams[0]!.url, "A Sample Film");
    await backend.player({ type: "seek_to", seconds: 1740 });
    await backend.player({ type: "stop" });
    const online = vi.spyOn(backend, "playStream");
    const offline = vi.spyOn(backend, "playDownload");
    const page = renderPage();
    await user.click(await screen.findByRole("button", { name: "Open A Sample Film" }));
    await user.click(await screen.findByRole("button", { name: "Download sample-https.mp4" }));
    await screen.findByText("Available offline");
    const [copy] = await backend.downloads();
    expect(copy).toMatchObject({ streamLocation: location, streamKind: "direct", status: "done" });
    expect(screen.queryByRole("button", { name: "Download sample.mp4" })).toBeNull();
    page.unmount();
    const home = renderApp("/");
    await user.click((await screen.findAllByRole("button", { name: /29:00 of/ }))[0]!);
    await waitFor(() => expect(usePlayer.getState().snapshot?.position).toBeCloseTo(1740, 0));
    expect(offline).toHaveBeenCalledWith(copy!.id);
    home.unmount();
    const movies = renderApp("/movies");
    await user.click(await screen.findByRole("button", { name: "Play A Sample Film" }));
    await waitFor(() => expect(offline).toHaveBeenCalledTimes(2));
    expect(online).not.toHaveBeenCalled();
    movies.unmount();
    vi.spyOn(window, "confirm").mockReturnValue(true);
    renderApp("/downloads");
    await user.click(await screen.findByRole("button", { name: "Remove A Sample Film" }));
    await screen.findByText("No downloads yet");
    expect(await backend.savedStreams()).toHaveLength(1);
  });

  it("queues a following HTTPS episode with languages chosen in Streams", async () => {
    mockAddon();
    resetStores();
    const user = userEvent.setup();
    renderPage();
    await user.click(await screen.findByRole("tab", { name: "TV Shows" }));
    await user.click(await screen.findByRole("button", { name: "Open A Sample Series" }));
    await user.click(await screen.findByText(/Download after this episode/));
    await user.selectOptions(await screen.findByLabelText("Offline audio"), "en");
    await user.selectOptions(screen.getByLabelText("Offline subtitles"), "sv");
    await user.click(screen.getAllByRole("button", { name: /Queue next episodes.*HTTPS/ })[0]!);
    await waitFor(async () => expect(await backend.downloads()).toHaveLength(1));
    const [copy] = await backend.downloads();
    const key = streamLocation(MANIFEST.id, SERIES_META.meta, { season: 1, episode: 2 });
    expect(copy).toMatchObject({ streamLocation: key, streamKind: "direct" });
    expect(offlineTracks(copy!.id, key)).toMatchObject({ audio: { language: "en" }, subtitle: { language: "sv" } });
  });

  it("starts the downloaded next episode from the series card without contacting a source", async () => {
    resetStores();
    const user = userEvent.setup();
    const location = streamLocation(MANIFEST.id, SERIES_META.meta, null);
    const series = { location, title: "Offline series", year: null, poster: null };
    await backend.setStreamTitle(series, true);
    await backend.rememberStreamCatalogue({ ...series, episodes: [[1, 1], [1, 2]] });
    await backend.setStreamWatched(location, [[1, 1]], true);
    const source = "https://example.test/Show.S01E02.mp4";
    const copy = await backend.downloadStream({ ...series, location: location + "/1/2", kind: "direct",
      filename: "Show.S01E02.mp4", quality: "720p", source }, source);
    const offline = vi.spyOn(backend, "playDownload");
    const play = vi.spyOn(backend, "playStream");
    renderApp("/tv");
    await user.click(await screen.findByRole("button", { name: "Play next episode" }));
    await waitFor(() => expect(offline).toHaveBeenCalledWith(copy.id));
    expect(play).not.toHaveBeenCalled();
    await act(async () => {
      await backend.player({ type: "seek_to", seconds: 1740 });
      await backend.player({ type: "stop" });
    });
    expect(await backend.streamProgress(location)).toContainEqual(expect.objectContaining({
      location: location + "/1/2", positionMs: 1740000,
    }));
  });

  it("downloads a saved episode magnet and plays it without reopening the torrent", async () => {
    resetStores();
    const user = userEvent.setup();
    const source = "magnet:?xt=urn:btih:" + "a".repeat(40);
    const location = streamLocation(MANIFEST.id, SERIES_META.meta, { season: 1, episode: 1 });
    await backend.saveStream({ location, source, kind: "torrent", title: "Series · S01E01", year: null,
      filename: "Series.S01E01.mkv", quality: "1080p", poster: null });
    const online = vi.spyOn(backend, "streamPluginTorrent");
    const offline = vi.spyOn(backend, "playDownload");
    renderApp("/tv");
    await user.click(await screen.findByRole("button", { name: "Download Series · S01E01" }));
    await screen.findByText(/Available offline/);
    const [copy] = await backend.downloads();
    expect(copy).toMatchObject({ kind: "episode", streamLocation: location, streamKind: "torrent" });
    await user.click(screen.getByRole("button", { name: "Play Series · S01E01" }));
    await waitFor(() => expect(offline).toHaveBeenCalledWith(copy!.id));
    expect(online).not.toHaveBeenCalled();
  });

  it("autoplays one matching HTTPS source after leaving Streams and stops at the finale", async () => {
    resetStores();
    const fetch = mockAddon();
    const play = vi.spyOn(backend, "playStream");
    const user = userEvent.setup();
    renderApp("/streams");
    await user.click(await screen.findByRole("tab", { name: "TV Shows" }));
    await user.click(await screen.findByRole("button", { name: "Open A Sample Series" }));
    await user.click(await screen.findByRole("button", { name: "Play series-s01e01-480.mp4" }));
    const first = streamLocation(MANIFEST.id, SERIES_META.meta, { season: 1, episode: 1 });
    const second = streamLocation(MANIFEST.id, SERIES_META.meta, { season: 1, episode: 2 });
    await waitFor(() => expect(usePlayer.getState().episode?.location).toBe(first));
    expect(screen.queryByRole("tab", { name: "TV Shows" })).toBeNull();
    await act(async () => { await backend.player({ type: "seek_to", seconds: 5832 }); });
    await waitFor(() => expect(usePlayer.getState().episode?.location).toBe(second), { timeout: 5000 });
    expect(play).toHaveBeenLastCalledWith(second, "https://archive.org/series-s01e02-480p.mp4",
      "A Sample Series · S01E02 · Stopover", undefined, { kind: "direct", url: "https://archive.org/series-s01e02-480p.mp4" }, true);
    await act(async () => { emit("player://ended", { reason: "eof", location: second }); });
    expect(usePlayer.getState().upcoming).toBeNull();
    expect(play).toHaveBeenCalledTimes(2);
    expect(fetch.mock.calls.filter(([url]) => String(url).includes("series%3A1%3A2.json"))).toHaveLength(1);
  });

  it("opens a new episode torrent from a saved series and falls back when a magnet fails", async () => {
    resetStores();
    const first = streamLocation(MANIFEST.id, SERIES_META.meta, { season: 1, episode: 1 });
    const second = streamLocation(MANIFEST.id, SERIES_META.meta, { season: 1, episode: 2 });
    const magnet = (c: string) => "magnet:?xt=urn:btih:" + c.repeat(40);
    await backend.saveStream({ location: first, source: magnet("a"), title: "A Sample Series · S01E01", year: 2010,
      poster: null, kind: "torrent", quality: "1080p", filename: "Show.S01E01.1080p.mkv" });
    const streams = { streams: [
      { url: "https://archive.org/other.mp4", title: "Show.S01E02.1080p.mp4" },
      { url: magnet("c"), title: "Show.S01E02.720p.mkv" },
      { url: magnet("b"), title: "Show.S01E02.1080p.mkv" },
    ] };
    setMockStreamPlugin({ id: OPEN_STREAMS, name: "Open Streams", version: "0.1.0", description: "" },
      `var KinoraOpenStreamsPlugin = { create: () => ({
        manifest: () => (${JSON.stringify(MANIFEST)}), meta: async () => (${JSON.stringify(SERIES_META)}),
        streams: async (type, id) => id === "ia:series:1:2" ? (${JSON.stringify(streams)}) : { streams: [] }
      }) };`);
    const open = vi.spyOn(backend, "streamPluginTorrent");
    const user = userEvent.setup();
    renderApp("/tv");
    await user.click(await screen.findByRole("button", { name: /Play A Sample Series · S01E01/ }));
    await waitFor(() => expect(usePlayer.getState().episode?.location).toBe(first));
    const preload = vi.spyOn(backend, "preloadStreamTorrent");
    await act(async () => { await backend.player({ type: "seek_to", seconds: 5770 });
      emit(PLAYER_STATE_EVENT, { ...await backend.playerState(), cacheSeconds: 30 }); });
    await waitFor(() => expect(preload).toHaveBeenCalledWith(
      { source: magnet("b"), season: 1, episode: 2, filename: "Show.S01E02.1080p.mkv" }, expect.any(AbortSignal)));
    expect(open).toHaveBeenCalledOnce();
    open.mockRejectedValueOnce(new Error("Unavailable"));
    act(() => {
      emit("player://ended", { reason: "eof", location: first });
      emit("player://ended", { reason: "eof", location: first });
    });
    await waitFor(() => expect(usePlayer.getState().episode?.location).toBe(second));
    expect(open).toHaveBeenNthCalledWith(2, { source: magnet("b"), season: 1, episode: 2, filename: "Show.S01E02.1080p.mkv" }, second);
    expect(open).toHaveBeenNthCalledWith(3, { source: magnet("c"), season: 1, episode: 2, filename: "Show.S01E02.720p.mkv" }, second);
    expect(open).toHaveBeenCalledTimes(3);
  });

  it("cancels a slow autoplay request with Android Back without taking over later", async () => {
    resetStores();
    const fetch = mockAddon();
    const user = userEvent.setup();
    const play = vi.spyOn(backend, "playStream");
    renderApp("/streams");
    await user.click(await screen.findByRole("tab", { name: "TV Shows" }));
    await user.click(await screen.findByRole("button", { name: "Open A Sample Series" }));
    await user.click(await screen.findByRole("button", { name: "Play series-s01e01-480.mp4" }));
    await waitFor(() => expect(usePlayer.getState().episode).not.toBeNull());
    let release!: (response: Response) => void;
    const slow = new Promise<Response>((resolve) => { release = resolve; });
    fetch.mockReturnValueOnce(slow);
    await act(async () => { await backend.player({ type: "seek_to", seconds: 5832 }); });
    await screen.findByText("Loading the next episode…", {}, { timeout: 5000 });
    act(() => { expect(goBack()).toBe(true); });
    expect(screen.queryByText("Loading the next episode…")).toBeNull();
    await act(async () => { release(json(MANIFEST)); await slow; });
    expect(play).toHaveBeenCalledTimes(1);
  });

  it.each(["stopped", "error", "queue", "repeat", "disabled"])("does not autoplay on %s", async (reason) => {
    resetStores();
    const fetch = mockAddon();
    const location = streamLocation(MANIFEST.id, SERIES_META.meta, { season: 1, episode: 1 });
    await backend.playStream(location, "https://archive.org/first.mp4", "Series");
    await useSettings.getState().load();
    const off = await usePlayer.getState().connect();
    try {
      if (reason === "disabled") await useSettings.getState().update((s) => { s.playback.autoplay_stream_episodes = false; });
      const queue = usePlayer.getState().queue!;
      usePlayer.setState({ episode: { location, year: null, kind: "direct", torrent: false, quality: "480p", filename: "first.mp4" },
        queue: { ...queue, hasNext: reason === "queue", repeat: reason === "repeat" ? "one" : "off" } });
      emit("player://ended", { location, reason: ["stopped", "error"].includes(reason) ? reason : "eof" });
      expect(usePlayer.getState().upcoming).toBeNull();
      expect(fetch).not.toHaveBeenCalled();
    } finally { off(); }
  });

  it("only checks existing transfers for a reported magnet and never adds or shares it automatically", async () => {
    resetStores();
    const hash = "b".repeat(40);
    const url = "magnet:?xt=urn:btih:" + hash;
    mockAddon({ streams: [{ url, title: "Movie.1080p.mkv" }, STREAMS.streams[1]!] });
    vi.spyOn(backend, "debridConnected").mockResolvedValue(true);
    vi.spyOn(backend, "debridProvider").mockResolvedValue("dmm");
    vi.spyOn(backend, "debridCached").mockResolvedValue([hash]);
    const existing = vi.spyOn(backend, "debridPlayExisting").mockRejectedValue(new Error("rd_file"));
    const local = vi.spyOn(backend, "streamPluginTorrent");
    const add = vi.spyOn(backend, "debridPlayTorrent");
    const direct = vi.spyOn(backend, "playStream");
    const user = userEvent.setup();
    renderPage();
    await user.click(await screen.findByRole("button", { name: "Open A Sample Film" }));
    const button = await screen.findByRole("button", { name: "Play now" });
    await waitFor(() => expect(button).toHaveAccessibleDescription(/RD\+ · Reported/));
    await user.click(button);
    await screen.findByText("Player page");
    expect(existing.mock.calls[0]?.[0].source).toBe(url);
    expect(direct).toHaveBeenCalledOnce();
    expect(local).not.toHaveBeenCalled();
    expect(add).not.toHaveBeenCalled();
  });

  it("filters reported RD+ sources by quality and only offers cloud playback in RD+ mode", async () => {
    resetStores();
    const a = "a".repeat(40), b = "b".repeat(40);
    const first = { streams: [
      { url: "magnet:?xt=urn:btih:" + a + "&tr=private", title: "Show.S01E01.1080p.mkv" },
      { url: "magnet:?xt=urn:btih:" + b, title: "Show.S01E01.720p.mkv" },
      { url: "https://archive.org/other.mp4", title: "Other.mp4" },
    ] };
    setMockStreamPlugin({ id: OPEN_STREAMS, name: "Open Streams", version: "0.1.0", description: "" },
      `var KinoraOpenStreamsPlugin = { create: () => ({
        manifest: () => (${JSON.stringify(MANIFEST)}), catalog: async () => (${JSON.stringify(SERIES_CATALOG)}),
        meta: async () => (${JSON.stringify(SERIES_META)}),
        streams: async () => (${JSON.stringify(first)}), listSources: () => ({sources: []})
      }) };`);
    vi.spyOn(backend, "debridConnected").mockResolvedValue(true);
    vi.spyOn(backend, "debridProvider").mockResolvedValue("dmm");
    const lookup = vi.spyOn(backend, "debridCached").mockResolvedValue([b]);
    const prepare = vi.spyOn(backend, "debridPlayTorrent").mockRejectedValue(new Error("rd_pending"));
    const user = userEvent.setup();
    renderApp("/streams");
    await user.click(await screen.findByRole("tab", { name: "TV Shows" }));
    await user.click(await screen.findByRole("button", { name: "Open A Sample Series" }));
    await screen.findByText(/Debrid Media Manager reports 1/);
    expect(lookup).toHaveBeenCalledWith("dmm", [a, b], expect.any(AbortSignal));
    expect(prepare).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "RD+" }));
    expect(screen.queryByText("Other.mp4")).toBeNull();
    expect(screen.queryByText("Show.S01E01.1080p.mkv")).toBeNull();
    expect(screen.queryByRole("button", { name: "Play Show.S01E01.720p.mkv" })).toBeNull();
    await user.click(screen.getByRole("button", { name: "1080p" }));
    await screen.findByText("No RD+ matches for this filter");
    await user.click(screen.getByRole("button", { name: "720p" }));
    await user.click(screen.getByRole("button", { name: "Play Show.S01E01.720p.mkv via Real-Debrid" }));
    expect(prepare.mock.calls[0]?.[0]).toMatchObject({ source: first.streams[1]!.url, episode: 1 });
    expect(lookup).toHaveBeenCalledOnce();
    expect(screen.queryByRole("button", { name: "Refresh RD+" })).toBeNull();
    // An expired magnet needs a fresh DMM check even within the cache TTL.
    // The failed source stays hidden even when DMM still reports it cached.
    lookup.mockResolvedValue([a, b]);
    prepare.mockRejectedValue(new Error("rd_expired"));
    await user.click(screen.getByRole("button", { name: "Play Show.S01E01.720p.mkv via Real-Debrid" }));
    await screen.findByRole("button", { name: "Play Show.S01E01.1080p.mkv via Real-Debrid" });
    expect(lookup).toHaveBeenCalledTimes(2);
    expect(screen.queryByText("Show.S01E01.720p.mkv")).toBeNull();
    await user.click(screen.getByRole("button", { name: "All" }));
    await screen.findByText("Other.mp4");
  });

  it("keeps magnet playback and autoplay on Real-Debrid even if preparation fails", async () => {
    resetStores();
    const source = "magnet:?xt=urn:btih:" + "a".repeat(40);
    const first = { streams: [{ url: source, title: "Show.S01E01.mkv" }] };
    const next = { streams: [
      { url: "https://archive.org/other.mp4", title: "Other.mp4" },
      { url: "magnet:?xt=urn:btih:" + "b".repeat(40), title: "Show.S01E02.mkv" },
    ] };
    setMockStreamPlugin({ id: OPEN_STREAMS, name: "Open Streams", version: "0.1.0", description: "" },
      `var KinoraOpenStreamsPlugin = { create: () => ({
        manifest: () => (${JSON.stringify(MANIFEST)}), catalog: async () => (${JSON.stringify(SERIES_CATALOG)}),
        meta: async () => (${JSON.stringify(SERIES_META)}),
        streams: async (type, id) => id === "ia:series:1:2" ? (${JSON.stringify(next)}) : (${JSON.stringify(first)}),
        listSources: () => ({sources: []})
      }) };`);
    vi.spyOn(backend, "debridConnected").mockResolvedValue(true);
    const prepare = vi.spyOn(backend, "debridPlayTorrent")
      .mockRejectedValueOnce(new Error("rd_pending"))
      .mockImplementationOnce(playCloudFile("T1", 7, "Show.S01E01.mkv", 800))
      .mockImplementationOnce(playCloudFile("T2", 9, "Show.S01E02.mkv", 900));
    const torrent = vi.spyOn(backend, "streamPluginTorrent");
    const direct = vi.spyOn(backend, "playStream");
    const play = vi.spyOn(backend, "debridPlay");
    const user = userEvent.setup();
    renderApp("/streams");
    await user.click(await screen.findByRole("tab", { name: "TV Shows" }));
    await user.click(await screen.findByRole("button", { name: "Open A Sample Series" }));
    const button = await screen.findByRole("button", { name: "Play Show.S01E01.mkv via Real-Debrid" });
    await user.click(button);
    await screen.findByText(/Real-Debrid is preparing this torrent/);
    expect(play).not.toHaveBeenCalled();
    await user.click(button);
    const location = streamLocation(MANIFEST.id, SERIES_META.meta, { season: 1, episode: 1 });
    await waitFor(() => expect(usePlayer.getState().episode?.location).toBe(location));
    expect(prepare.mock.calls.at(-1)?.[0]).toEqual({ source, filename: "Show.S01E01.mkv", season: 1, episode: 1 });
    act(() => emit("player://ended", { reason: "eof", location }));
    const nextLocation = streamLocation(MANIFEST.id, SERIES_META.meta, { season: 1, episode: 2 });
    await waitFor(() => expect(usePlayer.getState().episode?.location).toBe(nextLocation));
    expect(prepare).toHaveBeenLastCalledWith(expect.objectContaining({ source: next.streams[1]!.url, episode: 2 }),
      nextLocation, "A Sample Series · S01E02 · Stopover", undefined, expect.any(AbortSignal), true);
    expect(play).not.toHaveBeenCalled();
    expect(torrent).not.toHaveBeenCalled();
    expect(direct).not.toHaveBeenCalled();
  });

  it("saves an episode magnet and resolves it only on playback from TV Shows", async () => {
    resetStores();
    const source = "magnet:?xt=urn:btih:" + "b".repeat(40);
    const streams = { streams: [{ url: source, title: "Show.S01E01.mkv", "x-kinora": { kind: "torrent" } }] };
    setMockStreamPlugin({ id: OPEN_STREAMS, name: "Open Streams", version: "0.1.0", description: "" },
      `var KinoraOpenStreamsPlugin = { create: () => ({
        manifest: () => (${JSON.stringify(MANIFEST)}), catalog: async () => (${JSON.stringify(SERIES_CATALOG)}),
        meta: async () => (${JSON.stringify(SERIES_META)}), streams: async () => (${JSON.stringify(streams)}),
        listSources: () => ({sources: []})
      }) };`);
    const open = vi.spyOn(backend, "streamPluginTorrent");
    const user = userEvent.setup();
    const page = renderPage();
    await user.click(await screen.findByRole("tab", { name: "TV Shows" }));
    await user.click(await screen.findByRole("button", { name: "Open A Sample Series" }));
    await user.click(await screen.findByRole("button", { name: "Save Show.S01E01.mkv to library" }));
    await screen.findByRole("button", { name: "Remove Show.S01E01.mkv from library" });
    expect(open).not.toHaveBeenCalled();
    page.unmount();
    const movies = renderApp("/movies");
    await screen.findByText("No movie library yet");
    expect(screen.queryByText("Saved streams")).toBeNull();
    movies.unmount();
    renderApp("/tv");
    await user.click(await screen.findByRole("button", { name: /Play A Sample Series · S01E01/ }));
    await waitFor(() => expect(open).toHaveBeenCalledWith({ source, filename: "Show.S01E01.mkv", season: 1, episode: 1 }, expect.any(String)));
    expect((await backend.savedStreams())[0]?.source).toBe(source);
  });

  it("lists a saved film in search and removes it from Home", async () => {
    mockAddon();
    resetStores();
    const location = streamLocation(MANIFEST.id, META.meta, null);
    await backend.saveStream({ location, title: "A Sample Film", year: 1935, poster: null,
      filename: "film.mp4", source: null, kind: "direct", quality: "1080p" });
    const user = userEvent.setup();
    const page = renderApp("/search?q=sample");
    await screen.findByRole("button", { name: "Play A Sample Film" });
    expect(screen.queryByText("Nothing found")).toBeNull();
    page.unmount();
    renderApp("/");
    await user.click(await screen.findByRole("button", { name: "Remove A Sample Film from library" }));
    await waitFor(() => expect(screen.queryByText("Saved streams")).toBeNull());
    expect(await backend.savedStreams()).toHaveLength(0);
  });

  it("offers fresh sources for the same film if the saved torrent fails", async () => {
    resetStores();
    mockAddon();
    const location = streamLocation(MANIFEST.id, META.meta, null);
    await backend.saveStream({ location, title: "A Sample Film", year: 1935, poster: null,
      filename: "film.mp4", source: "magnet:?xt=urn:btih:" + "c".repeat(40), kind: "torrent", quality: "1080p" });
    vi.spyOn(backend, "streamPluginTorrent").mockRejectedValueOnce(new Error("unavailable"));
    const user = userEvent.setup();
    renderApp("/movies");
    await settleRoute();
    await user.click(await screen.findByRole("button", { name: "Play A Sample Film" }));
    await settleRoute();
    expect(await screen.findByRole("button", { name: "Play sample-https.mp4" })).toBeVisible();
    expect((await backend.savedStreams()).length).toBe(1);
  });

  it("focuses Play on TV and keeps manual sources a remote press away from the first episode", async () => {
    window.__KINORA_TV__ = true;
    const stop = startRemote();
    try {
      mockAddon();
      const user = userEvent.setup();
      renderPage();
      await user.click(await screen.findByRole("tab", { name: "TV Shows" }));
      await user.click(await screen.findByRole("button", { name: "Open A Sample Series" }));
      const play = await screen.findByRole("button", { name: "Play now S01E01" });
      await waitFor(() => expect(play).toHaveFocus());
      screen.getByRole("button", { name: "Back to shows" }).focus();
      await user.keyboard("{ArrowDown}");
      expect(play).toHaveFocus();
      await user.click(screen.getByRole("button", { name: "Choose source" }));
      expect(screen.getByRole("button", { name: "All" })).toHaveFocus();
    } finally {
      stop();
      delete window.__KINORA_TV__;
    }
  });

  it("cancels a slow TV source and restores the exact poster on the next Back", async () => {
    window.__KINORA_TV__ = true;
    try {
      mockAddon();
      const user = userEvent.setup();
      const play = vi.spyOn(backend, "playStream").mockImplementation(() => new Promise(() => {}));
      renderPage();
      await user.click(await screen.findByRole("tab", {name: "TV Shows"}));
      const poster = await screen.findByRole("button", {name:"Open A Sample Series"});
      await user.click(poster);
      const source = await screen.findByRole("button", {name:"Play series-s01e01-480.mp4"});
      await user.click(source);
      await waitFor(() => expect(play).toHaveBeenCalled());
      expect(screen.getByText("Cancel")).toBeInTheDocument();
      act(() => { expect(goBack()).toBe(true); });
      await waitFor(() => expect(source).toHaveFocus());
      act(() => { expect(goBack()).toBe(true); });
      expect(poster).toHaveFocus();
    } finally { delete window.__KINORA_TV__; }
  });

  it("restores the series grid, focus and scroll with Android Back", async () => {
    const fetch = mockAddon();
    const user = userEvent.setup();
    renderPage();
    await user.click(await screen.findByRole("tab", { name: "TV Shows" }));
    const button = await screen.findByRole("button", { name: "Open A Sample Series" });
    const main = screen.getByRole("main");
    main.scrollTop = 850;
    await user.click(button);
    await screen.findByRole("heading", { name: "Sources" });
    expect(main.scrollTop).toBe(0);
    act(() => { expect(goBack()).toBe(true); });
    expect(screen.getByRole("button", { name: "Open A Sample Series" })).toHaveFocus();
    expect(screen.getByRole("tab", { name: "TV Shows" })).toHaveAttribute("aria-selected", "true");
    expect(main.scrollTop).toBe(850);
    expect(fetch.mock.calls.filter(([url]) => String(url).includes("/catalog/series/"))).toHaveLength(1);
    expect(goBack()).toBe(false);
  });

  it.each(["torrent", "debrid", "unavailable"] as const)("reopens the exact %s file or offers the same episode at 29:00", async (mode) => {
    resetStores();
    mockAddon();
    const location = streamLocation(MANIFEST.id, SERIES_META.meta, { season: 1, episode: 1 });
    const hash = "b".repeat(40);
    const filename = "season/series-s01e01.mkv";
    const file = { filename, size: 800, infoHash: hash };
    const prepare = vi.spyOn(backend, "debridPlayTorrent").mockImplementation(playCloudFile("T5", 7, filename, 800));
    const rd = vi.spyOn(backend, "debridPlay");
    const torrent = vi.spyOn(backend, "streamPluginTorrent")
      .mockResolvedValueOnce({ ...file, url: "http://127.0.0.1:8000/t/expired" });
    if (mode === "unavailable") torrent.mockRejectedValueOnce(new Error("No peers"));
    else torrent.mockResolvedValueOnce({ ...file, url: "http://127.0.0.1:9000/t/fresh" });
    const direct = vi.spyOn(backend, "playStream");
    await playCatalogueStream({
      location, source: "magnet:?xt=urn:btih:" + hash + "&tr=private", filename: "series",
      title: "A Sample Series · S01E01 · Home Town", year: 2010, images: [], kind: "torrent",
      quality: "1080p", torrent: true, viaDebrid: mode === "debrid",
    }, new AbortController().signal);
    await backend.player({ type: "seek_to", seconds: 1740 });
    await backend.player({ type: "stop" });
    resetStores();
    const user = userEvent.setup();
    await useSettings.getState().load();
    render(<MemoryRouter><Routes>
      <Route path="/" element={<HomePage />} />
      <Route path="/streams" element={<StreamsPage />} />
      <Route path="/player" element={<h1>Player page</h1>} />
    </Routes></MemoryRouter>);
    await user.click((await screen.findAllByRole("button", { name: /29:00 of/ }))[0]!);
    if (mode === "unavailable") {
      await screen.findByText("Choose a source to resume at 29:00");
      expect((await backend.playbackPosition(location))?.positionMs).toBe(1740000);
      await user.click(await screen.findByRole("button", { name: "Play series-s01e01-480.mp4" }));
    }
    await screen.findByText("Player page");
    expect(usePlayer.getState().snapshot?.position).toBeCloseTo(1740, 0);
    if (mode === "debrid") {
      expect(prepare).toHaveBeenCalledTimes(1);
      expect(rd).toHaveBeenCalledTimes(1);
      expect(rd).toHaveBeenLastCalledWith("T5", 7, location, expect.any(String), undefined, expect.any(AbortSignal), false);
      expect(torrent).not.toHaveBeenCalled();
      expect(direct).not.toHaveBeenCalled();
    } else {
      expect(torrent).toHaveBeenLastCalledWith({ source: hash, filename, season: 1, episode: 1 }, location);
      if (mode === "torrent") expect(direct.mock.calls.at(-1)?.[1]).toBe("http://127.0.0.1:9000/t/fresh");
    }
  });

  it("skips the expired HTTPS replay and an alternate cut from Home at 29:00", async () => {
    resetStores();
    const location = streamLocation(MANIFEST.id, META.meta, null);
    const url = "https://archive.org/Film.1080p.mp4";
    const fresh = "https://archive.org/Film.720p.mp4";
    mockAddon({ streams: [{ url }, { url: "https://archive.org/Film.Extended.mp4" }, { url: fresh }] });
    await backend.playStream(location, url, META.meta.name, undefined, { kind: "direct", url });
    await backend.player({ type: "seek_to", seconds: 1740 });
    await backend.player({ type: "stop" });
    const check = vi.spyOn(backend, "checkPlaySource").mockRejectedValueOnce(new Error("addon_source"));
    const direct = vi.spyOn(backend, "playStream");
    const user = userEvent.setup();
    renderApp("/");
    await user.click((await screen.findAllByRole("button", { name: /29:00 of/ }))[0]!);
    await waitFor(() => expect(direct).toHaveBeenCalledOnce());
    expect(direct.mock.calls[0]?.slice(0, 2)).toEqual([location, fresh]);
    expect(check.mock.calls.map(([link]) => link)).toEqual([url, fresh]);
    await waitFor(() => expect(usePlayer.getState().snapshot?.position).toBeGreaterThanOrEqual(1740));
  });

  it("rechecks hard limits before reusing a Home history link of unknown size", async () => {
    resetStores();
    savePlayPreferences({ ...defaults, maxGiB: "1", retry: false });
    const location = streamLocation(MANIFEST.id, META.meta, null);
    const url = "https://archive.org/Film.1080p.mp4";
    const fresh = "https://archive.org/Film.720p.mp4";
    mockAddon({ streams: [{ url }, { url: fresh, behaviorHints: { videoSize: 1024 ** 3 } }] });
    await backend.playStream(location, url, META.meta.name, undefined, { kind: "direct", url });
    await backend.player({ type: "seek_to", seconds: 1740 });
    await backend.player({ type: "stop" });
    const check = vi.spyOn(backend, "checkPlaySource");
    const user = userEvent.setup();
    renderApp("/");
    await user.click((await screen.findAllByRole("button", { name: /29:00 of/ }))[0]!);
    await waitFor(() => expect(check).toHaveBeenCalledOnce());
    expect(check).toHaveBeenCalledWith(fresh);
  });

  it("lets viewers bypass the last source from the Continue watching card", async () => {
    resetStores();
    mockAddon();
    const location = streamLocation(MANIFEST.id, SERIES_META.meta, { season: 1, episode: 1 });
    const url = "https://archive.org/series.mp4";
    await backend.playStream(location, url, "A Sample Series", undefined, { kind: "direct", url });
    await backend.player({ type: "seek_to", seconds: 1740 });
    await backend.player({ type: "stop" });
    const play = vi.spyOn(backend, "playStream");
    renderApp("/");
    await userEvent.click(await screen.findByRole("button", { name: /^Sources for/ }));
    await settleRoute();
    await screen.findByText("Choose a source to resume at 29:00");
    expect(play).not.toHaveBeenCalled();
  });

  it("resolves the same episode from Home and carries 29:00 from a vanished torrent to HTTPS", async () => {
    mockAddon();
    const play = vi.spyOn(backend, "playStream");
    const location = streamLocation(MANIFEST.id, SERIES_META.meta, { season: 1, episode: 1 });
    await backend.playStream(location, "http://127.0.0.1:8000/t/expired/1/0/old.mkv", "A Sample Series");
    await backend.player({ type: "seek_to", seconds: 1740 });
    await backend.player({ type: "stop" });
    const user = userEvent.setup();
    await useSettings.getState().load();
    render(<MemoryRouter><Routes>
      <Route path="/" element={<HomePage />} />
      <Route path="/streams" element={<StreamsPage />} />
      <Route path="/player" element={<h1>Player page</h1>} />
    </Routes></MemoryRouter>);
    await user.click((await screen.findAllByRole("button", { name: /29:00 of/ }))[0]!);
    expect(await screen.findByText("Choose a source to resume at 29:00")).toBeInTheDocument();
    await user.click(await screen.findByRole("button", { name: "Play series-s01e01-480.mp4" }));
    await screen.findByText("Player page");
    expect(play).toHaveBeenLastCalledWith(location, SERIES_EPISODE_ONE.streams[1]!.url, "A Sample Series · S01E01 · Home Town", undefined, { kind: "direct", url: SERIES_EPISODE_ONE.streams[1]!.url }, false);
    expect(usePlayer.getState().snapshot?.position).toBeCloseTo(1740, 0);
    expect((await backend.playStream(streamLocation(MANIFEST.id, SERIES_META.meta, { season: 1, episode: 2 }), "https://archive.org/2.mp4", "Next")).start).toBe(0);
  });

  it("changes sources during a stalled play without waiting for the next checkpoint", async () => {
    mockAddon();
    const location = streamLocation(MANIFEST.id, META.meta, null);
    await backend.playStream(location, "https://archive.org/old.mp4", "A Sample Film");
    await backend.player({ type: "pause" });
    await backend.player({ type: "seek_to", seconds: 1740 });
    await usePlayer.getState().refresh();
    const user = userEvent.setup();
    render(<MemoryRouter><Routes>
      <Route path="/" element={<PlayerPage />} />
      <Route path="/streams" element={<StreamsPage />} />
      <Route path="/player" element={<h1>Player page</h1>} />
    </Routes></MemoryRouter>);
    await user.click(screen.getByRole("button", { name: "Choose another source" }));
    expect(await screen.findByText("Choose a source to resume at 29:00")).toBeVisible();
    await user.click(await screen.findByRole("button", { name: "Play sample-https.mp4" }));
    await screen.findByText("Player page");
    expect(usePlayer.getState().snapshot?.position).toBeCloseTo(1740, 0);
  });

  it("offers a new film source from an idle player after a failed stream", async () => {
    mockAddon();
    const location = streamLocation(MANIFEST.id, META.meta, null);
    await backend.playStream(location, "https://archive.org/old.mp4", "A Sample Film");
    await backend.player({ type: "stop" });
    await usePlayer.getState().refresh();
    const user = userEvent.setup();
    render(<MemoryRouter><Routes>
      <Route path="/" element={<PlayerPage />} />
      <Route path="/streams" element={<StreamsPage />} />
    </Routes></MemoryRouter>);
    await user.click(screen.getByRole("button", { name: "Choose another source" }));
    expect(await screen.findByRole("button", { name: "Play sample-https.mp4" })).toBeVisible();
  });

  it("recovers a legacy URL via search and only moves progress to the matching episode", async () => {
    mockAddon();
    const previous = "http://127.0.0.1:4444/t/old/0/0/A.Sample.Series.S01E01.1080p.mkv";
    await backend.playerOpen(previous);
    await backend.player({ type: "seek_to", seconds: 1740 });
    await backend.player({ type: "stop" });
    const resume = await streamResume(previous, 1740000);
    expect(resume).toMatchObject({ title: "A Sample Series", episode: { season: 1, episode: 1 } });
    renderPage(resume);
    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: "Open A Sample Series" }));
    expect(await screen.findByText("Choose a source to resume at 29:00")).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Play series-s01e01-480.mp4" }));
    await screen.findByText("Player page");
    expect(usePlayer.getState().snapshot?.position).toBeCloseTo(1740, 0);
    expect((await backend.continueWatching(20)).some((p) => p.location === previous)).toBe(false);
  });

  it("never substitutes the first episode for a missing one", async () => {
    const fetch = mockAddon();
    const key = streamLocation(MANIFEST.id, SERIES_META.meta, { season: 2, episode: 1 });
    renderPage(await streamResume(key, 1740000));
    expect(await screen.findByRole("alert")).toHaveTextContent("S02E01 is unavailable");
    expect(fetch.mock.calls.some(([url]) => String(url).includes("/stream/series/"))).toBe(false);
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

  it("only requests saved pages from Open Streams and can retry the connection", async () => {
    await useSettings.getState().load();
    const fetchMock = vi.fn(async () => json({ ...MANIFEST, id: "another.addon" }));
    vi.stubGlobal("fetch", fetchMock);
    const user = userEvent.setup();
    render(<MemoryRouter initialEntries={["/settings/pages"]}>
      <Routes><Route path="/settings/:tab" element={<SettingsPage />} /></Routes>
    </MemoryRouter>);
    await screen.findByText("Connect to Open Streams to manage pages.");
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("button", { name: "Add page" })).not.toBeInTheDocument();
    fetchMock.mockResolvedValueOnce(json(MANIFEST)).mockResolvedValueOnce(json({ sources: [] }));
    await user.click(screen.getByRole("button", { name: "Try again" }));
    expect(await screen.findByRole("button", { name: "Add page" })).toBeVisible();
  });

  it("edits and deletes an installed plugin's pages directly from Settings", async () => {
    await useSettings.getState().load();
    setMockStreamPlugin({ id: OPEN_STREAMS, name: "Open Streams", version: "0.1.0", description: "" },
      `var KinoraOpenStreamsPlugin = { create: () => ({
        manifest: () => (${JSON.stringify(MANIFEST)}),
        listSources: () => ({ sources: [{ id: "saved", name: "Saved films", type: "movie", url: "https://pages.test/films" }] }),
        updateSource: (id, body) => ({ source: { ...body, id, type: "movie" } }),
        deleteSource: (id) => ({ ok: id === "saved" })
      }) };`);
    const user = userEvent.setup();
    render(<MemoryRouter initialEntries={["/settings/pages"]}>
      <Routes><Route path="/settings/:tab" element={<SettingsPage />} /></Routes>
    </MemoryRouter>);
    await screen.findByText("Saved films");
    await user.click(screen.getByRole("button", { name: "Edit" }));
    const name = screen.getByLabelText("Page name");
    await user.clear(name);
    await user.type(name, "Renamed films");
    await user.click(screen.getByRole("button", { name: "Save page" }));
    await screen.findByText("Renamed films");
    await user.click(screen.getByRole("button", { name: "Delete" }));
    await waitFor(() => expect(screen.queryByText("Renamed films")).not.toBeInTheDocument());
  });

  it("adds and tests a page in Settings and browses its catalog in Streams", async () => {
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
      if (url === `${DEFAULT_ADDON_URL}/stream/series/ia%3Aseries%3A1%3A2.json`) {
      return json({ streams: [
        { url: "http://127.0.0.1:8787/torrent/series/1", title: "series-s01e02-4k.mkv", "x-kinora": { kind: "torrent" } },
        { url: "https://archive.org/series-s01e02-1080p.mp4", title: "series-s01e02-1080p.mp4" },
        { url: "https://archive.org/series-s01e02-480p.mp4", title: "series-s01e02-480p.mp4" },
      ] });
    }
    return json({ error: "not found" }, 404);
    });
    vi.stubGlobal("fetch", fetchMock);
    const user = userEvent.setup();
    await useSettings.getState().load();
    const settings = render(<MemoryRouter initialEntries={["/settings/interface"]}>
      <Routes><Route path="/settings/:tab" element={<SettingsPage />} /></Routes>
    </MemoryRouter>);
    await user.click(screen.getByRole("link", { name: "Pages you add" }));
    await user.click(await screen.findByRole("button", { name: "Add page" }));
    expect(await screen.findByRole("heading", { level: 3, name: "Add a page to scrape" })).toBeInTheDocument();
    await user.type(screen.getByLabelText("Page name"), "Open Films");
    await user.type(screen.getByLabelText("Page address"), "https://pages.test/films");
    await user.type(screen.getByLabelText("Item selector"), "article");
    await user.click(screen.getByRole("button", { name: "Test page" }));
    expect(await screen.findByText("Found 1 film")).toBeInTheDocument();
    expect(screen.getByText(/Found 1 video link: film\.mp4/)).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Save page" }));
    await screen.findByText("Open Films");
    expect(sources).toHaveLength(1);
    expect(sources[0]).toMatchObject({ name: "Open Films", url: "https://pages.test/films", itemSelector: "article" });

    settings.unmount();
    fetchMock.mockClear();
    await openFilmCatalog();
    expect(screen.queryByText("Pages you add")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Add page" })).not.toBeInTheDocument();
    expect(fetchMock.mock.calls.some(([url]) => String(url).endsWith("/sources"))).toBe(false);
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
      if (url === `${DEFAULT_ADDON_URL}/stream/series/ia%3Aseries%3A1%3A2.json`) {
      return json({ streams: [
        { url: "http://127.0.0.1:8787/torrent/series/1", title: "series-s01e02-4k.mkv", "x-kinora": { kind: "torrent" } },
        { url: "https://archive.org/series-s01e02-1080p.mp4", title: "series-s01e02-1080p.mp4" },
        { url: "https://archive.org/series-s01e02-480p.mp4", title: "series-s01e02-480p.mp4" },
      ] });
    }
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

describe("Stremio stream providers", () => {
  const torrentio = { id: "addon", name: "Torrentio", host: "torrentio.strem.fun", torrentio: true, types: ["movie", "series"] };
  const hit = { key: "chosen", hash: null, fileIdx: null, title: "", name: "[RD+] Torrentio\n1080p", filename: "Sample.S01E02.mkv", size: 123000000, cached: true };
  function catalogue() {
    const meta = { meta: { ...SERIES_META.meta, externalUrl: "https://www.imdb.com/title/tt1234567/" } };
    setMockStreamPlugin({ id: OPEN_STREAMS, name: "Open Streams", version: "0.1.0", description: "" },
      `var KinoraOpenStreamsPlugin = { create: () => ({
        manifest: () => (${JSON.stringify(MANIFEST)}), catalog: async () => (${JSON.stringify(SERIES_CATALOG)}),
        meta: async () => (${JSON.stringify(meta)}),
        streams: async () => (${JSON.stringify(SERIES_EPISODE_ONE)}), listSources: () => ({sources: []})
      }) };`);
    vi.spyOn(backend, "debridConnected").mockResolvedValue(true);
    vi.spyOn(backend, "debridProvider").mockResolvedValue("off");
  }

  it("installs Torrentio with explicit consent and plays an RD+ episode with no local torrent or DMM", async () => {
    catalogue();
    const installed = vi.spyOn(backend, "stremioList").mockResolvedValue([]);
    const install = vi.spyOn(backend, "stremioInstall").mockResolvedValue([torrentio]);
    const streams = vi.spyOn(backend, "stremioStreams").mockResolvedValue([hit]);
    const cloud = vi.spyOn(backend, "stremioPlay");
    const local = vi.spyOn(backend, "streamPluginTorrent");
    const availability = vi.spyOn(backend, "debridCached");
    const user = userEvent.setup();
    const settings = await renderStreamSettings();
    await user.click(await screen.findByRole("button", { name: "Stremio add-ons" }));
    expect(await screen.findByText(/shares your Real-Debrid API token/)).toBeInTheDocument();
    expect(install).not.toHaveBeenCalled();
    await user.click(await screen.findByRole("button", { name: "Enable Torrentio with Real-Debrid" }));
    expect(install).toHaveBeenCalledWith(null);
    await screen.findByText("Torrentio is enabled");
    await user.click(screen.getByRole("button", { name: "Close" }));
    settings.unmount();
    installed.mockResolvedValue([torrentio]);
    renderPage();
    await user.click(await screen.findByRole("tab", { name: "TV Shows" }));
    await user.click(await screen.findByRole("button", { name: "Open A Sample Series" }));
    await user.click(await screen.findByRole("button", { name: /Stopover/ }));
    await waitFor(() => expect(streams).toHaveBeenLastCalledWith("addon", "tt1234567:1:2", false, expect.any(AbortSignal)));
    await user.click(await screen.findByRole("button", { name: "RD+" }));
    await user.click(screen.getByRole("button", { name: "1080p" }));
    expect(screen.queryByText("series-s01e01-480.mp4")).toBeNull();
    expect(screen.getByText("RD+ · Reported")).toBeVisible();
    expect(screen.getByText(/Cache reported by Torrentio/)).toHaveTextContent("Estimated from filename · MKV");
    expect(screen.queryByText(/Playback verified now/)).toBeNull();
    await user.click(screen.getByRole("button", { name: "Play Sample.S01E02.mkv via Real-Debrid" }));
    await screen.findByText("Player page");
    expect(cloud).toHaveBeenCalledWith(expect.objectContaining({ addon: "addon", video: "tt1234567:1:2", key: "chosen", cached: true }),
      expect.stringMatching(/\/1\/2$/), expect.stringContaining("Stopover"), undefined, expect.any(AbortSignal), false);
    expect(local).not.toHaveBeenCalled();
    expect(availability).not.toHaveBeenCalled();
  });

  it.each(["play", "choose"])("waits briefly for installed RD+ add-ons and respects a manual %s", async action => {
    catalogue();
    resetStores();
    const location = streamLocation(MANIFEST.id, SERIES_META.meta, null);
    const pin = { location, title: SERIES_META.meta.name, poster: null, year: null };
    await backend.setStreamTitle(pin, true);
    await backend.rememberStreamCatalogue({ ...pin, episodes: [[1, 1], [1, 2]] });
    const gate = pendingResult<(typeof torrentio)[]>();
    const list = vi.spyOn(backend, "stremioList").mockImplementation(() => gate.promise);
    vi.spyOn(backend, "stremioStreams").mockResolvedValue([{ ...hit, filename: "Show.S01E01.mkv" }]);
    const cloud = vi.spyOn(backend, "stremioPlay");
    const direct = vi.spyOn(backend, "playStream");
    const user = userEvent.setup();
    renderApp("/tv");
    await user.click(await screen.findByRole("button", { name: "Play next episode" }));
    await screen.findByRole("button", { name: "Play series-s01e01-480.mp4" });
    expect(direct).not.toHaveBeenCalled();
    if (action === "choose") await user.click(screen.getByRole("button", { name: "Choose source" }));
    await act(async () => gate.resolve([torrentio]));
    if (action === "play") {
      await waitFor(() => expect(cloud).toHaveBeenCalledOnce());
      expect(direct).not.toHaveBeenCalled();
    } else {
      await screen.findByRole("button", { name: "Play Show.S01E01.mkv via Real-Debrid" });
      await user.click(screen.getByRole("button", { name: "Play series-s01e01-480.mp4" }));
      expect(cloud).not.toHaveBeenCalled();
      expect(direct).toHaveBeenCalledOnce();
    }
    expect(list).toHaveBeenCalledOnce();
  });

  it("verifies just the RD+ source playing this episode", async () => {
    catalogue();
    resetStores();
    const location = streamLocation(MANIFEST.id, SERIES_META.meta, { season: 1, episode: 2 });
    vi.spyOn(backend, "stremioList").mockResolvedValue([torrentio]);
    vi.spyOn(backend, "stremioStreams").mockResolvedValue([hit, { ...hit, key: "other", filename: "Other.S01E02.mkv" }]);
    await backend.playStream(location, "https://example.test/episode.mkv", "A Sample Series");
    const snapshot = (await backend.playerState())!;
    usePlayer.setState({ snapshot, playingCloudKey: JSON.stringify(["addon", "chosen"]) });
    const user = userEvent.setup();
    renderPage();
    await user.click(await screen.findByRole("tab", { name: "TV Shows" }));
    await user.click(await screen.findByRole("button", { name: "Open A Sample Series" }));
    await screen.findByText("RD+ · Verified");
    expect(screen.getByText(/Playback verified now/)).toBeVisible();
    expect(screen.getByText("RD+ · Reported")).toBeVisible();
    act(() => usePlayer.setState({ snapshot: { ...snapshot, buffering: true } }));
    expect(screen.queryByText("RD+ · Verified")).toBeNull();
    expect(screen.getAllByText("RD+ · Reported")).toHaveLength(2);
  });

  it("continues at 29:00 on another RD+ link for the same episode and cut, without waiting for a slow add-on", async () => {
    catalogue();
    resetStores();
    const location = streamLocation(MANIFEST.id, SERIES_META.meta, { season: 1, episode: 2 });
    const replay = { kind: "stremio", addon: "addon", video: "tt1234567:1:2", key: hit.key, cached: true, filename: hit.filename };
    await mockCall("play_stream", { location, title: "A Sample Series · S01E02 · Stopover", replay });
    await backend.player({ type: "seek_to", seconds: 1740 });
    await backend.player({ type: "stop" });
    vi.spyOn(backend, "stremioList").mockResolvedValue([{ ...torrentio, id: "slow" }, torrentio]);
    const gate = pendingResult<(typeof hit)[]>();
    vi.spyOn(backend, "stremioStreams").mockImplementation(async (id) => id === "slow" ? gate.promise : [
      hit, { ...hit, key: "wrong", filename: "Sample.S01E03.mkv" },
      { ...hit, key: "different", filename: "Sample.S01E02.Extended.mkv" },
      { ...hit, key: "peer", cached: false, hash: "b".repeat(40) },
      { ...hit, key: "fresh", filename: "Other.S01E02.mkv" },
    ]);
    const play = vi.spyOn(backend, "stremioPlay").mockRejectedValueOnce(new Error("rd_expired"));
    const local = vi.spyOn(backend, "streamPluginTorrent");
    const add = vi.spyOn(backend, "debridPlayTorrent");
    const user = userEvent.setup();
    renderPage();
    await user.click(await screen.findByRole("tab", { name: "TV Shows" }));
    await user.click(await screen.findByRole("button", { name: "Open A Sample Series" }));
    const start = await screen.findByRole("button", { name: "Resume at 29:00 S01E02" });
    await waitFor(() => expect(start).toBeEnabled());
    expect(start).toHaveAccessibleDescription(/Last source/);
    await user.click(start);
    await screen.findByText("Player page");
    await act(async () => gate.resolve([hit]));
    expect(play.mock.calls.map(([link, at]) => [link.key, link.video, at])).toEqual([
      ["chosen", replay.video, location], ["fresh", replay.video, location],
    ]);
    expect(usePlayer.getState().snapshot?.position).toBeCloseTo(1740, 0);
    expect(local).not.toHaveBeenCalled();
    expect(add).not.toHaveBeenCalled();
  });

  it.each(["rd_auth", "rd_limit", "rd_network"])("stops automatic selection on %s", async code => {
    catalogue();
    resetStores();
    vi.spyOn(backend, "stremioList").mockResolvedValue([torrentio]);
    vi.spyOn(backend, "stremioStreams").mockResolvedValue([hit, { ...hit, key: "other" }]);
    const play = vi.spyOn(backend, "stremioPlay").mockRejectedValueOnce(new Error(code));
    const user = userEvent.setup();
    renderPage();
    await user.click(await screen.findByRole("tab", { name: "TV Shows" }));
    await user.click(await screen.findByRole("button", { name: "Open A Sample Series" }));
    await user.click(await screen.findByRole("button", { name: /S01E02 Stopover/ }));
    const start = await screen.findByRole("button", { name: "Play now S01E02" });
    await waitFor(() => expect(start).toBeEnabled());
    await user.click(start);
    await waitFor(() => expect(useToasts.getState().toasts.at(-1)?.kind).toBe("error"));
    expect(play).toHaveBeenCalledTimes(1);
    expect(screen.queryByText("Player page")).toBeNull();
  });

  it.each([true, false])("refreshes expired RD+ history for the same episode without starting a local torrent (automatic %s)", async automatic => {
    catalogue();
    resetStores();
    savePlayPreferences({ ...defaults, retry: automatic });
    const location = streamLocation(MANIFEST.id, SERIES_META.meta, { season: 1, episode: 2 });
    const replay = { kind: "stremio", addon: "addon", video: "tt1234567:1:2", key: hit.key, cached: true, filename: hit.filename };
    await mockCall("play_stream", { location, title: "A Sample Series · S01E02 · Stopover", replay });
    await backend.player({ type: "seek_to", seconds: 1740 });
    await backend.player({ type: "stop" });
    vi.spyOn(backend, "stremioList").mockResolvedValue([torrentio]);
    const streams = vi.spyOn(backend, "stremioStreams").mockResolvedValue([
      hit,
      { ...hit, key: "fresh", filename: "New.S01E02.mkv" },
      { ...hit, key: "peer", cached: false, hash: "b".repeat(40), filename: "Peer.S01E02.mkv" },
    ]);
    const local = vi.spyOn(backend, "streamPluginTorrent");
    const play = vi.spyOn(backend, "stremioPlay").mockRejectedValueOnce(new Error("rd_expired"));
    const user = userEvent.setup();
    await useSettings.getState().load();
    render(<MemoryRouter><Routes>
      <Route path="/" element={<HomePage />} />
      <Route path="/streams" element={<StreamsPage />} />
      <Route path="/player" element={<h1>Player page</h1>} />
    </Routes></MemoryRouter>);
    await user.click((await screen.findAllByRole("button", { name: /29:00 of/ }))[0]!);
    if (!automatic) {
      await screen.findByText("Choose a source to resume at 29:00");
      const alternative = await screen.findByRole("button", { name: "Play New.S01E02.mkv via Real-Debrid" });
      expect(screen.queryByText(hit.filename)).toBeNull();
      expect(screen.queryByText("Peer.S01E02.mkv")).toBeNull();
      expect(play).toHaveBeenCalledTimes(1);
      expect((await backend.playbackPosition(location))?.positionMs).toBe(1740000);
      await user.click(alternative);
    }
    await screen.findByText("Player page");
    expect(streams).toHaveBeenLastCalledWith("addon", replay.video, true, expect.any(AbortSignal));
    expect(play).toHaveBeenCalledTimes(2);
    expect(play).toHaveBeenLastCalledWith(expect.objectContaining({ video: replay.video, key: "fresh" }),
      location, expect.stringContaining("Stopover"), undefined, expect.any(AbortSignal), false);
    expect(usePlayer.getState().snapshot?.position).toBeCloseTo(1740, 0);
    expect(local).not.toHaveBeenCalled();
  });

  it("refreshes RD+ when a signed URL expires during playback", async () => {
    catalogue();
    resetStores();
    const location = streamLocation(MANIFEST.id, SERIES_META.meta, { season: 1, episode: 2 });
    const replay = { kind: "stremio" as const, addon: "addon", video: "tt1234567:1:2", key: hit.key, cached: true, filename: hit.filename };
    await playCatalogueStream({ location, stremio: replay, kind: "direct", filename: hit.filename,
      title: "A Sample Series · S01E02 · Stopover", source: "stremio:" + hit.key, images: [],
      year: null, quality: "1080p", torrent: false }, new AbortController().signal);
    await backend.player({ type: "seek_to", seconds: 720 });
    await backend.player({ type: "stop" });
    vi.spyOn(backend, "stremioList").mockResolvedValue([torrentio]);
    const streams = vi.spyOn(backend, "stremioStreams").mockResolvedValue([
      hit, { ...hit, key: "fresh", filename: "New.S01E02.mkv" },
    ]);
    const off = await usePlayer.getState().connect();
    try {
      emit(PLAYER_ERROR_EVENT, { location, message: "rd_expired" });
      const user = userEvent.setup();
      render(<MemoryRouter><Routes>
        <Route path="/" element={<PlayerPage />} />
        <Route path="/streams" element={<StreamsPage />} />
      </Routes></MemoryRouter>);
      await user.click(screen.getByRole("button", { name: "Choose another source" }));
      await screen.findByText("Choose a source to resume at 12:00");
      await screen.findByRole("button", { name: "Play New.S01E02.mkv via Real-Debrid" });
      expect(streams).toHaveBeenLastCalledWith("addon", replay.video, true, expect.any(AbortSignal));
      expect(screen.queryByText(hit.filename)).toBeNull();
    } finally { off(); }
  });

  it("keeps local sources behind an explicit choice when all RD+ hits have expired", async () => {
    catalogue();
    vi.spyOn(backend, "stremioList").mockResolvedValue([torrentio]);
    const streams = vi.spyOn(backend, "stremioStreams").mockResolvedValue([hit]);
    vi.spyOn(backend, "stremioPlay").mockRejectedValue(new Error("addon_source"));
    const local = vi.spyOn(backend, "streamPluginTorrent");
    const user = userEvent.setup();
    renderPage();
    await user.click(await screen.findByRole("tab", { name: "TV Shows" }));
    await user.click(await screen.findByRole("button", { name: "Open A Sample Series" }));
    await user.click(await screen.findByRole("button", { name: /Stopover/ }));
    await user.click(await screen.findByRole("button", { name: "Play Sample.S01E02.mkv via Real-Debrid" }));
    await screen.findByText("No RD+ matches for this filter");
    expect(screen.queryByText("series-s01e01-480.mp4")).toBeNull();
    streams.mockResolvedValue([{ ...hit, key: "new", filename: "New.S01E02.mkv" }]);
    await user.click(screen.getByRole("button", { name: "Refresh RD+" }));
    await screen.findByRole("button", { name: "Play New.S01E02.mkv via Real-Debrid" });
    await user.click(screen.getByRole("button", { name: "Show all sources" }));
    expect(await screen.findByText("series-s01e01-480.mp4")).toBeVisible();
    expect(screen.queryByRole("button", { name: "Play series-s01e01-480.mp4" })).toBeNull();
    expect(local).not.toHaveBeenCalled();
  });

  it("discards late results after an episode switch and keeps the catalogue when a lookup fails", async () => {
    catalogue();
    vi.spyOn(backend, "stremioList").mockResolvedValue([torrentio]);
    let finish!: (sources: typeof hit[]) => void;
    const slow = new Promise<typeof hit[]>((resolve) => { finish = resolve; });
    const streams = vi.spyOn(backend, "stremioStreams").mockReturnValueOnce(slow).mockRejectedValue(new Error("addon_limit"));
    const user = userEvent.setup();
    renderPage();
    await user.click(await screen.findByRole("tab", { name: "TV Shows" }));
    await user.click(await screen.findByRole("button", { name: "Open A Sample Series" }));
    await waitFor(() => expect(streams).toHaveBeenCalledWith("addon", "tt1234567:1:1", false, expect.any(AbortSignal)));
    await user.click(await screen.findByRole("button", { name: /Stopover/ }));
    await screen.findByText(/rate limiting requests/);
    expect(streams.mock.calls[0]?.[3]?.aborted).toBe(true);
    await user.click(screen.getByRole("button", { name: "Try again" }));
    await waitFor(() => expect(streams).toHaveBeenLastCalledWith("addon", "tt1234567:1:2", true, expect.any(AbortSignal)));
    await act(async () => finish([hit]));
    expect(screen.queryByText(hit.filename)).toBeNull();
    expect(await screen.findByText("series-s01e01-480.mp4")).toBeInTheDocument();
  });

  it("clears a private manifest link and removes an installed add-on by id", async () => {
    catalogue();
    const custom = { ...torrentio, name: "Sample add-on", host: "provider.example", torrentio: false };
    const install = vi.spyOn(backend, "stremioInstall").mockResolvedValue([custom]);
    const remove = vi.spyOn(backend, "stremioRemove").mockResolvedValue([]);
    const user = userEvent.setup();
    await renderStreamSettings();
    await user.click(await screen.findByRole("button", { name: "Stremio add-ons" }));
    const field = screen.getByLabelText("Stremio manifest link");
    const url = "stremio://provider.example/secret/manifest.json";
    await user.type(field, url);
    await user.click(screen.getByRole("button", { name: "Install add-on" }));
    expect(install).toHaveBeenCalledWith(url);
    expect(field).toHaveValue("");
    expect(JSON.stringify(localStorage)).not.toContain("secret");
    await user.click(await screen.findByRole("button", { name: "Remove Sample add-on" }));
    expect(remove).toHaveBeenCalledWith("addon");
    expect(screen.queryByText("Sample add-on")).toBeNull();
  });
});
