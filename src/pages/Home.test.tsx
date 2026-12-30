import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { backend } from "@/services/backend";
import { defaultSettings, mockCall, resetMock } from "@/services/mock";
import { resetStores, renderApp, seed } from "@/test/app";
import { useSettings } from "@/stores/settings";
import type { Download, RemoteServer } from "@/types/api";

const root = "kinora-stream://v1/org.kinora.open-streams/series/tt1234567";
const title = { title: "Night sky", poster: null, location: root, year: 2026 };
const remote: RemoteServer = { id: 8, name: "Den", url: "https://server.example", username: "A", createdAt: 0, streamMaxHeight: null };
beforeEach(() => { resetMock(); resetStores(); });
afterEach(() => { vi.restoreAllMocks(); resetStores(); });

it("can play the local feature immediately even when all other sources hang", async () => {
  await seed("movies");
  vi.spyOn(backend, "remoteServers").mockResolvedValue([remote]);
  vi.spyOn(backend, "remoteItems").mockImplementation(() => new Promise(() => {}));
  vi.spyOn(backend, "remoteResumeRow").mockImplementation(() => new Promise(() => {}));
  vi.spyOn(backend, "streamPlugins").mockImplementation(() => new Promise(() => {}));
  const play = vi.spyOn(backend, "playItem");
  renderApp("/");
  const feature = await screen.findByRole("region", { name: "Featured" });
  expect(feature).toHaveTextContent("The Long Thaw");
  fireEvent.click(within(feature).getByRole("button", { name: "Resume at 41:00" }));
  await waitFor(() => expect(play).toHaveBeenCalledWith(1001, true));
});

it("requests no server or catalog offline, reconnects, and removes stale server rows when offline again", async () => {
  await seed("movies");
  await mockCall("add_remote_server", { name: "Den", address: "studio.local:8686", username: "demo", password: "preview" });
  const network = vi.spyOn(backend, "remoteItems");
  const providers = vi.spyOn(backend, "streamPlugins");
  const online = vi.spyOn(navigator, "onLine", "get").mockReturnValue(false);
  renderApp("/");
  await screen.findByRole("region", { name: "Featured" });
  expect(network).not.toHaveBeenCalled();
  expect(providers).not.toHaveBeenCalled();
  online.mockReturnValue(true);
  act(() => { window.dispatchEvent(new Event("online")); });
  expect(await screen.findByRole("link", { name: /The Quiet Orchard/ })).toHaveAttribute("href", "/remote/1?library=1&item=102");
  expect(network).toHaveBeenCalled();
  expect(providers).toHaveBeenCalled();
  online.mockReturnValue(false);
  act(() => { window.dispatchEvent(new Event("offline")); });
  await waitFor(() => expect(screen.queryByRole("link", { name: /The Quiet Orchard/ })).toBeNull());
  expect(screen.getByRole("region", { name: "Featured" })).toHaveTextContent("The Long Thaw");
});

it("keeps a saved show and plays its exact downloaded next episode with the internet off", async () => {
  vi.spyOn(navigator, "onLine", "get").mockReturnValue(false);
  await backend.setStreamTitle(title, true);
  await backend.rememberStreamCatalogue({ ...title, episodes: [[1,1],[1,2]] });
  const initial = renderApp("/");
  await screen.findByRole("heading", { name: "My list" });
  initial.unmount();
  resetStores();
  const copies = [1,2].map(n => ({ id: n, streamLocation: root + "/1/" + n, status: "done" } as Download));
  vi.spyOn(backend, "downloads").mockResolvedValue(copies);
  const play = vi.spyOn(backend, "playDownload").mockResolvedValue({ location: root + "/1/1", start: 0 });
  renderApp("/");
  const feature = await screen.findByRole("region", { name: "Featured" });
  expect(feature).toHaveTextContent("S01E01");
  fireEvent.click(within(feature).getByRole("button", { name: "Play now" }));
  await waitFor(() => expect(play.mock.calls[0]?.[0]).toBe(1));
});

it("honors the saved order and never shows a hidden row in Featured", async () => {
  await seed("movies");
  await seed("tv");
  const settings = defaultSettings();
  settings.interface.home_sections = ["featured", "recently_added_movies", "recently_added_shows"];
  settings.interface.home_order = ["recently_added_shows", "recently_added_movies", "featured"];
  await backend.saveSettings(settings);
  renderApp("/");
  const feature = await screen.findByRole("region", { name: "Featured" });
  expect(feature).toHaveTextContent("Harbour Lights");
  expect(feature).not.toHaveTextContent("The Long Thaw");
  expect(screen.queryByRole("heading", { name: "Continue watching" })).toBeNull();
  const headings = screen.getAllByRole("heading", { level: 2 }).map(h => h.textContent);
  expect(headings.slice(0, 3)).toEqual(["Recently added shows", "Recently added movies", "Harbour Lights"]);
});

it("can rearrange a row in Settings and still has its new place after another load", async () => {
  const page = renderApp("/settings/interface");
  fireEvent.click(await screen.findByRole("button", { name: "Move up · Next up" }));
  await waitFor(() => expect(useSettings.getState().settings?.interface.home_order?.[1]).toBe("next_up"));
  page.unmount();
  resetStores();
  renderApp("/settings/interface");
  await screen.findByRole("switch", { name: "Next up" });
  const toggles = screen.getAllByRole("switch");
  expect(toggles.indexOf(screen.getByRole("switch", { name: "Next up" }))).toBeLessThan(
    toggles.indexOf(screen.getByRole("switch", { name: "Continue watching" })));
});

it("offers the first unwatched episode offline with a TV-only library and shares the card lookup", async () => {
  await seed("tv");
  vi.spyOn(navigator, "onLine", "get").mockReturnValue(false);
  const settings = defaultSettings();
  settings.interface.home_sections = ["featured", "recently_added_shows"];
  settings.interface.home_order = [...settings.interface.home_sections];
  await backend.saveSettings(settings);
  const lookup = vi.spyOn(backend, "nextForShow");
  const play = vi.spyOn(backend, "playItem");
  renderApp("/");
  const feature = await screen.findByRole("region", { name: "Featured" });
  const show = (await backend.homeRows()).recentlyAddedShows[0]!;
  expect(feature).toHaveTextContent(show.title);
  expect(lookup.mock.calls.filter(([id]) => id === show.id)).toHaveLength(1);
  const next = await lookup.mock.results.find((_, i) => lookup.mock.calls[i]?.[0] === show.id)?.value;
  fireEvent.click(within(feature).getAllByRole("button")[0]!);
  await waitFor(() => expect(play.mock.calls[0]?.[0]).toBe(next?.id));
});
