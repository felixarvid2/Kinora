// The phone interface (the Android app): navigation, the film screen, the
// file picker and the back button, against the mock backend.

import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { createMemoryRouter, RouterProvider } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { routes } from "./App";
import { goBack } from "@/lib/back";
import { backend, pickDiagnosticsDestination, pickFolder, pickHistoryDestination, pickMediaFile } from "@/services/backend";
import { emit, mockCall, resetMock } from "@/services/mock";
import { resetDevice } from "@/services/mockDevice";
import { useDevicePicker } from "@/stores/devicePicker";
import { usePlayer } from "@/stores/player";

const FILM = "/storage/emulated/0/Movies/Heat (1995).mkv";

let router: ReturnType<typeof createMemoryRouter>;

async function start(path = "/") {
  router = createMemoryRouter(routes, { initialEntries: [path] });
  render(<RouterProvider router={router} />);
  await screen.findByRole("navigation", { name: "Main" });
}

const at = () => router.state.location.pathname;

beforeEach(() => {
  resetMock();
  resetDevice(true);
  usePlayer.setState({ snapshot: null, queue: null });
  useDevicePicker.setState({ request: null });
  vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Mozilla/5.0 (Linux; Android 14; Pixel 6)");
  vi.stubGlobal("matchMedia", () => ({ matches: true, addEventListener: () => {}, removeEventListener: () => {} }));
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe("navigation", () => {
  it("opens Streams directly and keeps More selected for Music", async () => {
    await start();
    const nav = within(screen.getByRole("navigation", { name: "Main" }));
    const streams = nav.getByRole("link", { name: "Streams" });
    const more = nav.getByRole("link", { name: "More" });
    fireEvent.click(streams);
    expect(at()).toBe("/streams");
    expect(streams).toHaveAttribute("aria-current", "page");
    fireEvent.click(more);
    fireEvent.click(within(screen.getByRole("main")).getByRole("link", { name: "Music" }));
    expect(at()).toBe("/music");
    expect(more).toHaveAttribute("aria-current", "page");
    expect(streams).not.toHaveAttribute("aria-current");
  });

  it("has every page of the app within two taps", async () => {
    await start();
    const nav = screen.getByRole("navigation", { name: "Main" });
    expect(within(nav).getAllByRole("link").map((l) => l.textContent)).toEqual(["Home", "Movies", "TV Shows", "Streams", "More"]);
    expect(screen.getByRole("searchbox", { name: "Search all libraries" })).toBeVisible();
    fireEvent.click(within(nav).getByRole("link", { name: "More" }));
    const main = screen.getByRole("main");
    expect(within(main).getAllByRole("link").map((l) => l.getAttribute("href"))).toEqual(["/collections", "/playlists", "/music", "/network", "/downloads", "/plugins", "/settings"]);
    fireEvent.click(within(main).getByRole("link", { name: "Settings" }));
    await waitFor(() => expect(at()).toBe("/settings"));
    expect(within(nav).getByRole("link", { name: "More" })).toHaveAttribute("aria-current", "page");
  });
});

describe("a film", () => {
  it("minimises on Back, stays above other pages and restores without reopening", async () => {
    const area = vi.spyOn(backend, "setVideoArea").mockResolvedValue();
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 54, 394, 654));
    const watching = vi.spyOn(backend, "watching").mockResolvedValue();
    await start("/movies");
    await act(async () => void (await mockCall("player_open", { location: FILM })));
    await waitFor(() => expect(at()).toBe("/player"));
    expect(await screen.findByRole("button", { name: "Pause" })).toBeVisible();
    expect(document.documentElement).toHaveClass("watching");
    expect(screen.queryByRole("navigation", { name: "Main" })).toBeNull();
    expect(watching).toHaveBeenLastCalledWith(true, 1920, 1080, true);

    fireEvent.click(screen.getByRole("button", { name: "Back" }));
    await waitFor(() => expect(at()).toBe("/movies"));
    expect(document.documentElement).not.toHaveClass("watching");
    expect(document.documentElement).toHaveClass("mini-video");
    expect(watching).toHaveBeenLastCalledWith(false, 1920, 1080, true);
    expect(area).toHaveBeenLastCalledWith({ x: 64, y: 517, width: 318, height: 179 });
    fireEvent.click(screen.getByRole("button", { name: "Pause" }));
    await waitFor(() => expect(watching).toHaveBeenLastCalledWith(false, 1920, 1080, false));
    fireEvent.click(screen.getByRole("link", { name: "Streams" }));
    expect(at()).toBe("/streams");
    fireEvent.click(screen.getByRole("button", { name: "Open full screen" }));
    await waitFor(() => expect(at()).toBe("/player"));
    expect(watching).toHaveBeenLastCalledWith(true, 1920, 1080, false);
    expect(area).toHaveBeenLastCalledWith(null);
    expect(document.documentElement).not.toHaveClass("mini-video");
    expect(document.documentElement).toHaveClass("watching");
    expect(usePlayer.getState().snapshot?.location).toBe(FILM);
    await act(async () => { await router.navigate(-1); });
    fireEvent.click(screen.getByRole("button", { name: "Stop video" }));
    await waitFor(() => expect(watching).toHaveBeenLastCalledWith(false, 0, 0, false));
    expect(document.documentElement).not.toHaveClass("mini-video");
    expect(area).toHaveBeenLastCalledWith(null);
  });

  it("drags within the content without opening the film and adjusts to rotation", async () => {
    const area = vi.spyOn(backend, "setVideoArea").mockResolvedValue();
    const bounds = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 54, 394, 654));
    vi.stubGlobal("devicePixelRatio", 2);
    await start("/movies");
    await act(async () => void (await mockCall("player_open", { location: FILM })));
    fireEvent.click(await screen.findByRole("button", { name: "Back" }));
    const mini = await screen.findByRole("button", { name: "Open full screen" });
    mini.setPointerCapture = vi.fn();
    mini.hasPointerCapture = () => true;
    fireEvent.pointerDown(mini, { pointerId: 1, isPrimary: true, clientX: 240, clientY: 600, button: 0 });
    fireEvent.pointerMove(mini, { pointerId: 1, clientX: 40, clientY: 10 });
    fireEvent.pointerUp(mini, { pointerId: 1 });
    fireEvent.click(mini, { detail: 1 });
    expect(at()).toBe("/movies");
    expect(area).toHaveBeenLastCalledWith({ x: 24, y: 132, width: 636, height: 358 });
    bounds.mockReturnValue(new DOMRect(0, 54, 800, 220));
    fireEvent(window, new Event("resize"));
    expect(area).toHaveBeenLastCalledWith({ x: 24, y: 132, width: 307, height: 172 });
    fireEvent.click(mini);
    await waitFor(() => expect(at()).toBe("/player"));
  });

  it("keeps a stream awake before video dimensions arrive, releases on pause and hands off to Cast", async () => {
    const watching = vi.spyOn(backend, "watching").mockResolvedValue();
    await start("/streams");
    const location = "kinora-stream://v1/demo/series/show/1/1";
    await act(async () => {
      await backend.playStream(location, "https://example.test/episode.mp4", "Episode 1");
      // Freeze the mock timer and drive subsequent mpv snapshots explicitly.
      await backend.player({ type: "pause" });
    });
    await waitFor(() => expect(at()).toBe("/player"));
    const stream = { ...(await backend.playerState())!, width: null, height: null, buffering: true, paused: false };
    act(() => usePlayer.setState({ snapshot: stream }));
    expect(watching).toHaveBeenLastCalledWith(true, 0, 0, true);
    const playing = { ...stream, width: 1280, height: 720, buffering: false };
    act(() => usePlayer.setState({ snapshot: playing }));
    expect(watching).toHaveBeenLastCalledWith(true, 1280, 720, true);
    act(() => usePlayer.setState({ snapshot: { ...playing, paused: true } }));
    expect(watching).toHaveBeenLastCalledWith(true, 1280, 720, false);
    act(() => usePlayer.setState({ snapshot: { ...playing, buffering: true } }));
    expect(watching).toHaveBeenLastCalledWith(true, 1280, 720, true);
    await act(async () => { await router.navigate(-1); });
    expect(document.documentElement).toHaveClass("mini-video");
    expect(watching).toHaveBeenLastCalledWith(false, 1280, 720, true);
    act(() => usePlayer.setState({ snapshot: { ...playing, castDevice: "TV" } }));
    expect(watching).toHaveBeenLastCalledWith(false, 0, 0, false);
    expect(document.documentElement).not.toHaveClass("mini-video");
  });

  it("shows and hides the controls with a tap, and skips with a double tap", async () => {
    await start();
    await act(async () => void (await mockCall("player_open", { location: FILM })));
    const send = vi.spyOn(usePlayer.getState(), "send");
    fireEvent.click(await screen.findByRole("button", { name: "Hide the controls" }), { clientX: innerWidth / 2 });
    expect(screen.queryByRole("button", { name: "Pause" })).toBeNull();
    const screenArea = screen.getByRole("button", { name: "Show the controls" });
    fireEvent.click(screenArea, { clientX: innerWidth * 0.9 });
    fireEvent.click(screenArea, { clientX: innerWidth * 0.9 });
    expect(send).toHaveBeenCalledExactlyOnceWith({ type: "seek_by", seconds: 10 });
    // Each tap after that skips on.
    fireEvent.click(screenArea, { clientX: innerWidth * 0.9 });
    expect(send).toHaveBeenCalledTimes(2);
    expect(screen.getByText("+20 s")).toBeVisible();
    // The double tap did not show the controls.
    await act(() => new Promise<void>((resolve) => setTimeout(resolve, 350)));
    expect(screen.queryByRole("button", { name: "Pause" })).toBeNull();
    fireEvent.click(screenArea, { clientX: innerWidth / 2 });
    expect(await screen.findByRole("button", { name: "Pause" })).toBeVisible();
  });

  it("leaves music on the page it was started from", async () => {
    await start("/music");
    await act(async () => void (await mockCall("player_open", { location: "/storage/emulated/0/Music/song.flac" })));
    expect(await screen.findByRole("link", { name: "Now playing" })).toBeVisible();
    expect(at()).toBe("/music");
    expect(screen.queryByRole("button", { name: "Open full screen" })).toBeNull();
  });
});

describe("the back button", () => {
  it("closes what is open, last opened first, and then leaves the rest to Android", async () => {
    await start();
    await act(async () => void (await mockCall("player_open", { location: FILM })));
    expect(goBack()).toBe(false);
    fireEvent.click(await screen.findByRole("button", { name: "Subtitles" }));
    expect(screen.getByRole("menuitemradio", { name: "Off" })).toBeVisible();
    act(() => void expect(goBack()).toBe(true));
    expect(screen.queryByRole("menuitemradio", { name: "Off" })).toBeNull();
    expect(goBack()).toBe(false);
  });
});

describe("the file picker", () => {
  // The picker remembers the last visited folder for this app session.
  // Exercise that behaviour within a test, independently of test order.
  async function openMovies() {
    const folder = await screen.findByRole("heading", { level: 3, name: /^(Internal storage|Movies)$/ });
    if (folder.textContent === "Internal storage") {
      fireEvent.click(screen.getByRole("button", { name: "Movies" }));
    }
    await screen.findByRole("heading", { level: 3, name: "Movies" });
  }

  it("asks for access first, and goes on when it is given", async () => {
    resetDevice(false);
    await start();
    let picked: Promise<string | null>;
    act(() => void (picked = pickMediaFile()));
    fireEvent.click(await screen.findByRole("button", { name: "Allow access", hidden: true }));
    await openMovies();
    // The film, but not its subtitles or poster.
    fireEvent.click(await screen.findByRole("button", { name: "Heat (1995).mkv" }));
    expect(screen.queryByRole("button", { name: "poster.jpg" })).toBeNull();
    await expect(picked!).resolves.toBe(FILM);
  });

  it("goes up a folder with back, and closes at the top", async () => {
    await start();
    let picked: Promise<string | null>;
    // Let the mock access check and first folder read finish before
    // inspecting the picker. The selection stays pending until Back.
    await act(async () => { picked = pickFolder(); });
    await openMovies();
    fireEvent.click(await screen.findByRole("button", { name: "Series" }));
    await screen.findByRole("heading", { name: "Series" });
    act(() => void goBack());
    await screen.findByRole("heading", { name: "Movies" });
    act(() => void goBack());
    await screen.findByRole("heading", { name: "Internal storage" });
    act(() => void goBack());
    await expect(picked!).resolves.toBeNull();
  });

  it("picks the open folder, and a name to save under", async () => {
    await start();
    let picked: Promise<string | null>;
    act(() => void (picked = pickFolder()));
    await openMovies();
    fireEvent.click(screen.getByRole("button", { name: "Choose this folder" }));
    await expect(picked!).resolves.toBe("/storage/emulated/0/Movies");

    act(() => void (picked = pickHistoryDestination()));
    await screen.findByRole("heading", { name: "Movies" });
    fireEvent.change(screen.getByRole("textbox", { name: "File name" }), { target: { value: "seen.json" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await expect(picked!).resolves.toBe("/storage/emulated/0/Movies/seen.json");
  });

  it("only offers to save a new diagnostics file with the JSON extension", async () => {
    await start();
    let picked: Promise<string | null>;
    act(() => void (picked = pickDiagnosticsDestination()));
    await openMovies();
    const name = screen.getByRole("textbox", { name: "File name" });
    const save = screen.getByRole("button", { name: "Save" });
    fireEvent.change(name, { target: { value: "REPORT.json" } });
    expect(save).toBeDisabled();
    expect(screen.getByRole("alert")).toHaveTextContent("This name is taken.");
    fireEvent.change(name, { target: { value: "test.txt" } });
    expect(save).toBeDisabled();
    expect(screen.getByRole("alert")).toHaveTextContent(".json");
    fireEvent.change(name, { target: { value: "json" } });
    expect(save).toBeDisabled();
    fireEvent.change(name, { target: { value: "new.json" } });
    fireEvent.click(save);
    await expect(picked!).resolves.toBe("/storage/emulated/0/Movies/new.json");
  });

  it("shows what another app opens, whatever was in the way", async () => {
    await start();
    let picked: Promise<string | null>;
    act(() => void (picked = pickFolder()));
    await openMovies();
    act(() => emit("device://opened", "content://media/20"));
    await expect(picked!).resolves.toBeNull();
    await waitFor(() => expect(at()).toBe("/player"));
  });
});
