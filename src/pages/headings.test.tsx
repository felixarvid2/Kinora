// Every page draws exactly one level-one heading. `useRouteFocus` takes it for
// the document title, the content landmark and the polite page announcement, so
// a page with none is announced as just "Kinora" and a page with two has no
// single name. Each page below is rendered in the states it opens in, against
// the in-memory mock backend, and checked after its answers have arrived.

import { act, render, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { MemoryRouter, Route, Routes } from "react-router";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { mockCall, resetMock } from "@/services/mock";
import { populate } from "@/services/mockLibrary";
import { useLibraries } from "@/stores/libraries";
import { usePlayer } from "@/stores/player";
import { useScans } from "@/stores/scans";
import { useSettings } from "@/stores/settings";
import type { Library, LibraryKind } from "@/types/api";
import { CollectionDetailPage, CollectionsPage } from "./Collections";
import { DownloadsPage } from "./Downloads";
import { HomePage } from "./Home";
import { ItemDetailPage } from "./ItemDetail";
import { LibraryPage } from "./Library";
import { MorePage } from "./More";
import { MediaServerPage, NetworkBrowserPage, NetworkPage } from "./Network";
import { PersonPage } from "./Person";
import { PlayerPage } from "./Player";
import { PlaylistDetailPage, PlaylistsPage } from "./Playlists";
import { PluginsPage } from "./Plugins";
import { RemoteServerPage } from "./RemoteServer";
import { SearchPage } from "./Search";
import { SettingsPage } from "./Settings";
import { StreamsPage } from "./Streams";

type View = ReturnType<typeof render>;

let disconnects: (() => void)[] = [];

/** Mirrors what `AppLayout` loads when the app opens. */
beforeEach(async () => {
  resetMock();
  useLibraries.setState({ libraries: [], loaded: false });
  usePlayer.setState({ snapshot: null, queue: null });
  useScans.setState({ running: {}, lastReport: {}, revision: 0 });
  useSettings.setState({ settings: null });
  await useSettings.getState().load();
  await useLibraries.getState().refresh();
});

afterEach(() => {
  disconnects.forEach((off) => off());
  disconnects = [];
});

/** A library with the sample items a scan would have added. */
async function seed(kind: LibraryKind): Promise<Library> {
  const library = await mockCall<Library>("create_library", { name: `Test ${kind}`, kind });
  populate(library.id, kind);
  await useLibraries.getState().refresh();
  return library;
}

function renderPage(path: string, pattern: string, element: ReactNode): View {
  return render(
    <MemoryRouter initialEntries={[path]}>
      <Routes>
        <Route path={pattern} element={element} />
      </Routes>
    </MemoryRouter>,
  );
}

/** Gives the mock's promises and effects a moment to land after the answers. */
async function settle() {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 20));
  });
}

/**
 * Checks that the page draws exactly one `h1`, named `expected`, and still
 * exactly one after a settle pass, so a heading drawn once the answers arrive
 * cannot hide a second one.
 */
async function expectOneHeading(view: View, expected: string | RegExp) {
  const headings = () => Array.from(view.container.querySelectorAll("h1"));
  await waitFor(
    () => {
      expect(headings()).toHaveLength(1);
      expect(headings()[0]).toHaveTextContent(expected);
    },
    { timeout: 2000 },
  );
  await settle();
  expect(headings()).toHaveLength(1);
  expect(headings()[0]).toHaveTextContent(expected);
  view.unmount();
}

describe("home", () => {
  it("draws one heading with no library and with one", async () => {
    await expectOneHeading(renderPage("/", "/", <HomePage />), /^Good (night|morning|afternoon|evening)$/);

    await seed("movies");
    // A finished playback leaves a history entry, which the page lists.
    await mockCall("player_open", { location: "/media/loose/Concert.mkv", resume: false });
    await mockCall("player_command", { command: { type: "pause" } });
    await expectOneHeading(renderPage("/", "/", <HomePage />), /^Good (night|morning|afternoon|evening)$/);
  });
});

describe("more", () => {
  it("draws one heading", async () => {
    await expectOneHeading(renderPage("/more", "/more", <MorePage />), "More");
  });
});

describe("search", () => {
  it("draws one heading with no query, with matches and with none", async () => {
    await expectOneHeading(renderPage("/search", "/search", <SearchPage />), "Search");

    await seed("movies");
    await expectOneHeading(renderPage("/search?q=harbour", "/search", <SearchPage />), /^Results for “harbour”$/);
    await expectOneHeading(renderPage("/search?q=zzzz", "/search", <SearchPage />), /^Results for “zzzz”$/);
  });
});

describe("player", () => {
  it("draws one heading while idle and while a file plays", async () => {
    await expectOneHeading(renderPage("/player", "/player", <PlayerPage />), "Nothing is playing");

    await mockCall("player_open", { location: "/media/films/Harbour Lights (2019).mkv", resume: false });
    await mockCall("player_command", { command: { type: "pause" } });
    disconnects.push(await usePlayer.getState().connect());
    await expectOneHeading(renderPage("/player", "/player", <PlayerPage />), /Harbour Lights/);
  });
});

describe("library sections", () => {
  it("draw one heading with no library of their kind", async () => {
    await expectOneHeading(renderPage("/movies", "/movies", <LibraryPage section="movies" />), "Movies");
    await expectOneHeading(renderPage("/tv", "/tv", <LibraryPage section="tv" />), "TV Shows");
    await expectOneHeading(renderPage("/music", "/music", <LibraryPage section="music" />), "Music");
  });

  it("draw one heading with a library of their kind", async () => {
    await seed("movies");
    await seed("tv");
    await seed("music");
    await expectOneHeading(renderPage("/movies", "/movies", <LibraryPage section="movies" />), "Movies");
    await expectOneHeading(renderPage("/tv", "/tv", <LibraryPage section="tv" />), "TV Shows");
    await expectOneHeading(renderPage("/music", "/music", <LibraryPage section="music" />), "Music");
  });
});

describe("item detail", () => {
  it("draws one heading for an item and for one that is not there", async () => {
    await seed("movies");
    await expectOneHeading(renderPage("/item/1000", "/item/:id", <ItemDetailPage />), "Harbour Lights");
    await expectOneHeading(renderPage("/item/9999", "/item/:id", <ItemDetailPage />), "Item not available");
  });
});

describe("person", () => {
  it("draws one heading for a person and for one that is not there", async () => {
    await seed("movies");
    await expectOneHeading(renderPage("/person/101", "/person/:id", <PersonPage />), "Tomas Ekwall");
    await expectOneHeading(renderPage("/person/199", "/person/:id", <PersonPage />), "Person not found");
  });
});

describe("collections", () => {
  it("draw one heading in the list and in a detail", async () => {
    await expectOneHeading(renderPage("/collections", "/collections", <CollectionsPage />), "Collections");

    const created = await mockCall<{ id: number }>("create_collection", { name: "Comfort films", description: null, filter: null });
    await expectOneHeading(renderPage("/collections", "/collections", <CollectionsPage />), "Collections");
    await expectOneHeading(renderPage(`/collections/${created.id}`, "/collections/:id", <CollectionDetailPage />), "Comfort films");
    await expectOneHeading(renderPage("/collections/99", "/collections/:id", <CollectionDetailPage />), "Collection not found");
  });
});

describe("playlists", () => {
  it("draw one heading in the list and in a detail", async () => {
    await expectOneHeading(renderPage("/playlists", "/playlists", <PlaylistsPage />), "Playlists");

    const created = await mockCall<{ id: number }>("create_playlist", { name: "Sunday", rules: null });
    await expectOneHeading(renderPage("/playlists", "/playlists", <PlaylistsPage />), "Playlists");
    await expectOneHeading(renderPage(`/playlists/${created.id}`, "/playlists/:id", <PlaylistDetailPage />), "Sunday");
    await expectOneHeading(renderPage("/playlists/99", "/playlists/:id", <PlaylistDetailPage />), "Playlist not found");
  });
});

describe("network", () => {
  it("draw one heading in the list, a browse, an error and a media server", async () => {
    await expectOneHeading(renderPage("/network", "/network", <NetworkPage />), "Network");

    const source = await mockCall<{ id: number }>("add_network_source", {
      name: "NAS",
      uri: "smb://nas.local/media",
      username: "demo",
      password: "preview",
    });
    await expectOneHeading(renderPage("/network", "/network", <NetworkPage />), "Network");
    await expectOneHeading(renderPage(`/network/${source.id}?path=Movies`, "/network/:id", <NetworkBrowserPage />), "NAS");
    await expectOneHeading(renderPage("/network/99", "/network/:id", <NetworkBrowserPage />), "Network location");
    await expectOneHeading(
      renderPage(
        `/network/dlna?server=${encodeURIComponent("http://192.168.1.20:8200/rootDesc.xml")}`,
        "/network/dlna",
        <MediaServerPage />,
      ),
      "Living Room NAS",
    );
  });
});

describe("Kinora servers", () => {
  it("draw one heading for an added server and for one that is not there", async () => {
    const server = await mockCall<{ id: number }>("add_remote_server", {
      name: "Studio",
      address: "studio.local:8686",
      username: "demo",
      password: "preview",
    });
    await expectOneHeading(renderPage(`/remote/${server.id}`, "/remote/:id", <RemoteServerPage />), "Studio");
    await expectOneHeading(renderPage("/remote/99", "/remote/:id", <RemoteServerPage />), "Kinora server");
  });
});

describe("downloads", () => {
  it("draws one heading with no download and with one", async () => {
    await expectOneHeading(renderPage("/downloads", "/downloads", <DownloadsPage />), "Downloads");

    const server = await mockCall<{ id: number }>("add_remote_server", {
      name: "Studio",
      address: "studio.local:8686",
      username: "demo",
      password: "preview",
    });
    await mockCall("download_item", { id: server.id, item: 101 });
    await expectOneHeading(renderPage("/downloads", "/downloads", <DownloadsPage />), "Downloads");
  });
});

describe("streams", () => {
  it("draws one heading when the add-on is offline", async () => {
    await expectOneHeading(renderPage("/streams", "/streams", <StreamsPage />), "Streams");
  });
});

describe("plugins", () => {
  it("draws one heading with no plugin and with one", async () => {
    await expectOneHeading(renderPage("/plugins", "/plugins", <PluginsPage />), "Plugins");
    await mockCall("install_plugin", { path: "/plugins/tvmaze", granted: [] });
    await expectOneHeading(renderPage("/plugins", "/plugins", <PluginsPage />), "Plugins");
  });
});

describe("settings", () => {
  it("draws one heading on every tab", async () => {
    for (const tab of ["", "interface", "playback", "subtitles", "libraries", "metadata", "shortcuts", "data", "about"]) {
      const path = tab ? `/settings/${tab}` : "/settings";
      const pattern = tab ? "/settings/:tab" : "/settings";
      await expectOneHeading(renderPage(path, pattern, <SettingsPage />), "Settings");
    }
  });
});
