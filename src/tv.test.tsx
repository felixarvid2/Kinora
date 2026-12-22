// The app on a television: every move with the arrows, OK and Back of a
// remote control. jsdom has no layout, so the tests place things themselves.

import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { createMemoryRouter, RouterProvider } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { routes } from "./App";
import { goBack } from "@/lib/back";
import { choices, distance, next } from "@/lib/remote";
import { mockCall, resetMock } from "@/services/mock";
import { resetDevice } from "@/services/mockDevice";
import { usePlayer } from "@/stores/player";
import { useDevicePicker } from "@/stores/devicePicker";

const FILM = "/storage/emulated/0/Movies/Heat (1995).mkv";
const box = (left: number, top: number, width = 100, height = 40) => ({ left, top, right: left + width, bottom: top + height, width, height, x: left, y: top, toJSON: () => ({}) });

let router: ReturnType<typeof createMemoryRouter>;
const at = () => router.state.location.pathname;
const press = (key: string) => fireEvent.keyDown(document.activeElement ?? document.body, { key });

async function start(path = "/") {
  router = createMemoryRouter(routes, { initialEntries: [path] });
  render(<RouterProvider router={router} />);
  await screen.findByRole("main");
}

beforeEach(() => {
  resetMock();
  resetDevice(true);
  usePlayer.setState({ snapshot: null, queue: null });
  useDevicePicker.setState({ request: null });
  window.__KINORA_TV__ = true;
  vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Mozilla/5.0 (Linux; Android 14; TV)");
  // One column, in the order of the document.
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    return box(0, [...document.querySelectorAll("*")].indexOf(this) * 50) as DOMRect;
  });
});

afterEach(() => {
  delete window.__KINORA_TV__;
  vi.restoreAllMocks();
});

describe("which way", () => {
  it("only counts what lies that way", () => {
    const here = box(200, 200);
    expect(distance(here, box(400, 200), "ArrowRight")).not.toBeNull();
    expect(distance(here, box(400, 200), "ArrowLeft")).toBeNull();
    expect(distance(here, box(200, 100), "ArrowUp")).not.toBeNull();
    expect(distance(here, box(200, 100), "ArrowDown")).toBeNull();
    expect(distance(here, here, "ArrowRight")).toBeNull();
  });

  it("goes straight ahead before it goes aside", () => {
    const far = distance(box(0, 0), box(600, 0), "ArrowRight")!;
    const aside = distance(box(0, 0), box(110, 60), "ArrowRight")!;
    expect(far).toBeLessThan(aside);
  });

  it("does not go right to something above that only sticks out", () => {
    expect(distance(box(720, 240, 200, 340), box(744, 130, 176, 36), "ArrowRight")).toBeNull();
  });

  it("goes aside when nothing is straight ahead", () => {
    const a = document.createElement("button");
    vi.spyOn(a, "getBoundingClientRect").mockReturnValue(box(300, 500) as DOMRect);
    expect(next(box(0, 0), [a], "ArrowRight")).toBe(a);
  });
});

describe("a page", () => {
  beforeEach(async () => {
    const library = (await mockCall("create_library", { name: "Movies", kind: "movies" })) as { id: number };
    await mockCall("add_library_folder", { libraryId: library.id, path: "/media/movies" });
  });

  it("starts with something in focus, and the arrows move it", async () => {
    await start("/movies");
    await waitFor(() => expect(screen.getByRole("main")).toContainElement(document.activeElement as HTMLElement));
    const first = document.activeElement;
    press("ArrowDown");
    expect(document.activeElement).not.toBe(first);
    expect(document.activeElement).not.toBe(document.body);
    press("ArrowUp");
    expect(document.activeElement).toBe(first);
  });

  it("begins on the first film, not in the search box", async () => {
    await start("/movies");
    await waitFor(() => expect(document.activeElement).toHaveAttribute("href", document.querySelector('main a[href^="/item/"]')!.getAttribute("href")));
  });

  it("is where it was after a film's page and back", async () => {
    await start("/movies");
    const card = await waitFor(() => {
      const c = document.querySelector<HTMLElement>('main a[href^="/item/"]');
      expect(c).not.toBeNull();
      return c!;
    });
    const second = [...document.querySelectorAll<HTMLElement>('main a[href^="/item/"]')][1] ?? card;
    second.focus();
    fireEvent.click(second);
    await waitFor(() => expect(at()).toMatch(/^\/item\//));
    act(() => void router.navigate(-1));
    await waitFor(() => expect(at()).toBe("/movies"));
    await waitFor(() => expect(document.activeElement).toHaveAttribute("href", second.getAttribute("href")), { timeout: 3000 });
  });

  it("reaches the menu to the left only, on the page that is open", async () => {
    await start("/movies");
    const nav = screen.getByRole("navigation", { name: "Main" });
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
      return box(nav.contains(this) ? 0 : 500, [...document.querySelectorAll("*")].indexOf(this) * 50) as DOMRect;
    });
    await waitFor(() => expect(screen.getByRole("main")).toContainElement(document.activeElement as HTMLElement));
    for (let i = 0; i < 30; i++) press("ArrowUp");
    expect(nav).not.toContainElement(document.activeElement as HTMLElement);
    press("ArrowLeft");
    expect(document.activeElement).toHaveAttribute("href", "/movies");
    press("ArrowRight");
    expect(screen.getByRole("main")).toContainElement(document.activeElement as HTMLElement);
  });

  it("does not turn the volume or seek with the arrows", async () => {
    await start("/movies");
    await act(async () => void (await mockCall("player_open", { location: "/music/Song.mp3" })));
    const send = vi.spyOn(usePlayer.getState(), "send");
    ["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"].forEach(press);
    expect(send).not.toHaveBeenCalled();
  });

  it("leaves nothing out of reach that is not hidden", async () => {
    await start("/settings");
    const reached = new Set(choices(document.body));
    for (const el of document.querySelectorAll<HTMLElement>("main button:not(:disabled), main a[href], main select, main input")) expect(reached.has(el)).toBe(true);
  });
});

describe("a film", () => {
  const position = () => usePlayer.getState().snapshot!.position;
  const watch = async () => {
    await start("/movies");
    await act(async () => void (await mockCall("player_open", { location: FILM })));
    await waitFor(() => expect(at()).toBe("/player"));
    await screen.findByRole("button", { name: "Pause" });
  };

  it("begins on Pause; Back puts the controls away, then leaves", async () => {
    await watch();
    expect(screen.getByRole("button", { name: "Pause" })).toHaveFocus();
    act(() => void expect(goBack()).toBe(true));
    expect(screen.queryByRole("button", { name: "Pause" })).toBeNull();
    act(() => void expect(goBack()).toBe(false));
  });

  it("skips with left and right when the controls are away", async () => {
    await watch();
    act(() => void goBack());
    const before = position();
    press("ArrowRight");
    await waitFor(() => expect(position()).toBeGreaterThanOrEqual(before + 10));
    expect(screen.queryByRole("button", { name: "Pause" })).toBeNull();
    press("ArrowDown");
    expect(await screen.findByRole("button", { name: "Pause" })).toHaveFocus();
  });

  it("pauses with OK", async () => {
    await watch();
    act(() => void goBack());
    press("Enter");
    await waitFor(() => expect(usePlayer.getState().snapshot!.paused).toBe(true));
    expect(await screen.findByRole("button", { name: "Play" })).toHaveFocus();
  });

  it("opens a menu with the choice in focus and comes back to its button", async () => {
    await watch();
    const button = screen.getByRole("button", { name: /Subtitles/ });
    button.focus();
    fireEvent.click(button);
    await waitFor(() => expect(screen.getByRole("dialog")).toContainElement(document.activeElement as HTMLElement));
    act(() => void goBack());
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(button).toHaveFocus();
  });
});
