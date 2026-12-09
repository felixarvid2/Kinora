// Each page names itself with exactly one level-one heading: the one a screen
// reader announces when the page opens (see useRouteFocus).

import type { ReactElement } from "react";
import { act, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router";
import { beforeEach, describe, expect, it } from "vitest";
import { mockCall, resetMock } from "@/services/mock";
import { useLibraries } from "@/stores/libraries";
import { isActive, usePlayer } from "@/stores/player";
import type { ItemSummary, Library } from "@/types/api";
import { HomePage } from "./Home";
import { PlayerPage } from "./Player";
import { LibraryPage } from "./Library";
import { SearchPage } from "./Search";
import { ItemDetailPage } from "./ItemDetail";
import { PersonPage } from "./Person";
import { CollectionDetailPage, CollectionsPage } from "./Collections";
import { PlaylistDetailPage, PlaylistsPage } from "./Playlists";
import { MediaServerPage, NetworkBrowserPage, NetworkPage } from "./Network";
import { RemoteServerPage } from "./RemoteServer";
import { DownloadsPage } from "./Downloads";
import { PluginsPage } from "./Plugins";
import { SettingsPage } from "./Settings";

function renderPage(path: string, element: ReactElement) {
  return render(
    <MemoryRouter initialEntries={[path]}>
      <Routes>
        <Route path="*" element={element} />
      </Routes>
    </MemoryRouter>,
  );
}

/** Waits for the page to settle, then asserts that it has one h1. */
async function expectOneH1(path: string, element: ReactElement) {
  const view = renderPage(path, element);
  await waitFor(
    () => expect(screen.getAllByRole("heading", { level: 1 })).toHaveLength(1),
    { timeout: 4000 },
  );
  // Let the mock's answers land, so a heading drawn after them is counted too.
  await act(() => new Promise((resolve) => setTimeout(resolve, 50)));
  expect(screen.getAllByRole("heading", { level: 1 })).toHaveLength(1);
  view.unmount();
}

async function movieLibrary(): Promise<ItemSummary> {
  const library = await mockCall<Library>("create_library", { name: "Films", kind: "movies" });
  await mockCall("add_library_folder", { libraryId: library.id, path: "/media/films" });
  const [first] = await mockCall<ItemSummary[]>("list_items", { query: { limit: 1 } });
  return first!;
}

beforeEach(() => {
  resetMock();
  // The stores live outside the mock, so clear them too.
  useLibraries.setState({ libraries: [], loaded: false });
  usePlayer.setState({ snapshot: null, queue: null });
});

describe("page headings", () => {
  it("gives Home exactly one h1", async () => {
    await expectOneH1("/", <HomePage />);
  });

  it("gives Player exactly one h1", async () => {
    await expectOneH1("/player", <PlayerPage />);
  });

  it("gives the playing page exactly one h1", async () => {
    const off = await usePlayer.getState().connect();
    try {
      await usePlayer.getState().open("/media/films/Harbour Lights.mkv");
      expect(isActive(usePlayer.getState().snapshot)).toBe(true);
      await expectOneH1("/player", <PlayerPage />);
    } finally {
      off();
    }
  });

  it("gives the library sections exactly one h1", async () => {
    await movieLibrary();
    await useLibraries.getState().refresh();
    await expectOneH1("/movies", <LibraryPage section="movies" />);
    await expectOneH1("/tv", <LibraryPage section="tv" />);
    await expectOneH1("/music", <LibraryPage section="music" />);
  });

  it("gives an empty library exactly one h1", async () => {
    await useLibraries.getState().refresh();
    await expectOneH1("/movies", <LibraryPage section="movies" />);
  });

  it("gives Search exactly one h1", async () => {
    await expectOneH1("/search?q=lights", <SearchPage />);
  });

  it("gives Item detail exactly one h1", async () => {
    const item = await movieLibrary();
    await expectOneH1(`/item/${item.id}`, <ItemDetailPage />);
    await expectOneH1("/item/999999", <ItemDetailPage />);
  });

  it("gives Person exactly one h1", async () => {
    await movieLibrary();
    await expectOneH1("/person/100", <PersonPage />);
    await expectOneH1("/person/999", <PersonPage />);
  });

  it("gives the collections pages exactly one h1", async () => {
    await expectOneH1("/collections", <CollectionsPage />);
    const c = await mockCall<{ id: number }>("create_collection", { name: "Favourites" });
    await expectOneH1(`/collections/${c.id}`, <CollectionDetailPage />);
    await expectOneH1("/collections/999", <CollectionDetailPage />);
  });

  it("gives the playlists pages exactly one h1", async () => {
    await expectOneH1("/playlists", <PlaylistsPage />);
    const p = await mockCall<{ id: number }>("create_playlist", { name: "Evening" });
    await expectOneH1(`/playlists/${p.id}`, <PlaylistDetailPage />);
    await expectOneH1("/playlists/999", <PlaylistDetailPage />);
  });

  it("gives the network pages exactly one h1", async () => {
    await expectOneH1("/network", <NetworkPage />);
    const source = await mockCall<{ id: number }>("add_network_source", {
      name: "Living room NAS",
      uri: "https://nas.local/media",
    });
    await expectOneH1(`/network/${source.id}`, <NetworkBrowserPage />);
    await expectOneH1("/network/999", <NetworkBrowserPage />);
    await expectOneH1(
      `/network/dlna?server=${encodeURIComponent("http://192.168.1.20:8200/rootDesc.xml")}`,
      <MediaServerPage />,
    );
  });

  it("gives a server page exactly one h1", async () => {
    const server = await mockCall<{ id: number }>("add_remote_server", {
      name: "Studio",
      address: "studio.local:8686",
      username: "demo",
      password: "preview",
    });
    await expectOneH1(`/remote/${server.id}`, <RemoteServerPage />);
    await expectOneH1("/remote/999", <RemoteServerPage />);
  });

  it("gives Downloads exactly one h1", async () => {
    await expectOneH1("/downloads", <DownloadsPage />);
  });

  it("gives Plugins exactly one h1", async () => {
    await expectOneH1("/plugins", <PluginsPage />);
  });

  it("gives Settings exactly one h1", async () => {
    await expectOneH1("/settings/interface", <SettingsPage />);
    await expectOneH1("/settings/libraries", <SettingsPage />);
    await expectOneH1("/settings/shortcuts", <SettingsPage />);
  });
});
