// The app on a television: every move with the arrows, OK and Back of a
// remote control. jsdom has no layout, so the tests place things themselves.

import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createMemoryRouter, RouterProvider } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { routes } from "./App";
import { settleRoute } from "./test/app";
import { goBack } from "@/lib/back";
import { choices, distance, next } from "@/lib/remote";
import * as discover from "./services/discover";
import { backend } from "@/services/backend";
import { emit, mockCall, resetMock } from "@/services/mock";
import { useSettings } from "@/stores/settings";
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
  // The main landmark belongs to the layout. Wait for the first tab's
  // code before driving its controls with the remote.
  await settleRoute();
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

  it("finds Swedish speech, plays, seeks and returns to the episode with the D-pad", async () => {
    const user = userEvent.setup();
    const [item] = await backend.listItems({kinds:["movie"]});
    const version = {key:"pilot",title:"Test · S01E01",source:{kind:"local" as const,item:item!.id,file:1}};
    vi.spyOn(discover,"collect").mockResolvedValue({more:false,failed:false,rows:[
      {...version,text:["sv"],source:{...version.source,file:2}},
      {...version,audio:["en"],text:["sv"],source:{...version.source,file:3}},
      {...version,audio:["swe"]},
    ]});
    const play = vi.spyOn(backend,"playVersion");
    await start("/discover");
    const downTo = (target:HTMLElement) => {
      for (let i=0; i<16 && document.activeElement !== target; i++) press("ArrowDown");
      expect(target).toHaveFocus();
    };
    const audio = await screen.findByRole("button",{name:"Swedish audio"});
    await waitFor(() => expect(screen.getByRole("main")).toContainElement(document.activeElement as HTMLElement));
    downTo(audio);
    expect(screen.queryByRole("textbox")).toBeNull();
    await user.keyboard("{Enter}");
    downTo(screen.getByText(version.title).closest("button")!);
    await user.keyboard("{Enter}");
    expect(document.activeElement?.textContent).toContain("Swedish");
    await user.keyboard("{Enter}");
    await screen.findByRole("button",{name:"Pause"});
    expect(play).toHaveBeenCalledExactlyOnceWith(item!.id,1,true);
    const before = usePlayer.getState().snapshot!.position;
    act(() => { expect(goBack()).toBe(true); });
    press("ArrowRight");
    await waitFor(() => expect(usePlayer.getState().snapshot!.position).toBeGreaterThanOrEqual(before+10));
    act(() => { if (!goBack()) void router.navigate(-1); });
    await waitFor(() => expect(at()).toBe("/discover"));
    await waitFor(() => expect(screen.getByText(version.title).closest("button")).toHaveFocus());
    expect(screen.getByRole("button",{name:"Swedish audio"})).toHaveAttribute("aria-pressed","true");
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

  it("uses Back to close the rail and only mounts the global search editor on OK", async () => {
    await start("/movies");
    const film = await waitFor(() => {
      const el = document.querySelector<HTMLElement>("main [data-tv-card]");
      expect(el).toHaveFocus();
      return el!;
    });
    press("ArrowLeft");
    expect(document.activeElement).toHaveAttribute("href", "/movies");
    act(() => { expect(goBack()).toBe(true); });
    expect(film).toHaveFocus();
    press("ArrowLeft");
    const search = screen.getByRole("button", { name: "Search all libraries" });
    act(() => search.focus());
    expect(screen.queryByRole("searchbox")).toBeNull();
    press("Enter");
    expect(screen.getByRole("searchbox")).toHaveFocus();
    act(() => { window.dispatchEvent(new Event("kinora:keyboard-hidden")); });
    expect(screen.getByRole("button", { name: "Search all libraries" })).toHaveFocus();
    press("ArrowRight");
    expect(film).toHaveFocus();
  });

  it("reads just the two neighbouring poster boxes when holding Right", async () => {
    await start("/movies");
    const cards = [...document.querySelectorAll<HTMLElement>("main [data-tv-card]")];
    expect(cards.length).toBeGreaterThan(1);
    cards[0]!.focus();
    const layout = vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
      return box(cards.indexOf(this as HTMLElement) * 215, 0, 205, 320) as DOMRect;
    });
    layout.mockClear();
    press("ArrowRight");
    expect(cards[1]).toHaveFocus();
    expect(layout.mock.calls.length).toBeLessThanOrEqual(2);
  });

  it("uses the system voice result for the full search, never as a navigation URL", async () => {
    const voice = vi.spyOn(backend, "tvVoiceSearch").mockResolvedValue(true);
    const ready = vi.spyOn(backend, "tvPendingWatch");
    await start("/movies");
    await waitFor(() => expect(ready).toHaveBeenCalled());
    fireEvent.click(screen.getByRole("button", { name: "Voice search" }));
    expect(voice).toHaveBeenCalledOnce();
    act(() => emit("device://voice-search", "  Heat & Ice #2  "));
    await waitFor(() => expect(at()).toBe("/search"));
    expect(new URLSearchParams(router.state.location.search).get("q")).toBe("Heat & Ice #2");
    await waitFor(() => expect(screen.getByRole("button", { name: "Search all libraries" })).toHaveTextContent("Heat & Ice #2"));
    expect(screen.queryByRole("searchbox")).toBeNull();
  });

  it("checks launcher links on a cold and warm start and resumes the exact local version only after opt-in", async () => {
    const take = vi.spyOn(backend, "tvPendingWatch").mockResolvedValue(null);
    const save = vi.spyOn(backend, "tvWatchNext");
    const play = vi.spyOn(backend, "playVersion").mockResolvedValue({ location: FILM, start: 1740 });
    await start("/movies");
    await waitFor(() => expect(take).toHaveBeenCalled());
    take.mockResolvedValueOnce({ source: "library", id: 11, file: 27 });
    await act(async () => emit("device://watch-next", null));
    expect(play).not.toHaveBeenCalled();
    await act(async () => { await useSettings.getState().update(d => { d.interface.tv_watch_next = true; }); });
    expect(save).toHaveBeenCalled();
    take.mockResolvedValueOnce({ source: "library", id: 11, file: 27 });
    await act(async () => emit("device://watch-next", null));
    await waitFor(() => expect(play).toHaveBeenCalledWith(11, 27, true));
    expect(at()).toBe("/player");
  });

  it("pairs with a matching phone code only after local consent, and supports disconnect", async () => {
    const startPair = vi.spyOn(backend, "tvInvitePhone").mockResolvedValue({ id: "phone-1", url: "http://192.168.1.2:4500/#secret" });
    const check = vi.spyOn(backend, "tvPhoneStatus").mockResolvedValue({ state: "pending", code: 453921 });
    const confirm = vi.spyOn(backend, "tvConfirmPhone").mockResolvedValue(true);
    const stop = vi.spyOn(backend, "tvDisconnectPhone");
    await start("/settings/interface");
    const button = await screen.findByRole("button", { name: "Pair phone" });
    expect(startPair).not.toHaveBeenCalled();
    fireEvent.click(button);
    expect(await screen.findByText("453921")).toBeInTheDocument();
    expect(check).toHaveBeenCalledWith("phone-1");
    expect(confirm).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Codes match" }));
    await waitFor(() => expect(confirm).toHaveBeenCalledWith("phone-1", 453921));
    const rail = screen.getByRole("navigation", { name: "Main" });
    const disconnect = await waitFor(() => {
      const button = screen.getAllByRole("button", { name: "Disconnect phone" }).find(el => rail.contains(el));
      expect(button).toBeDefined();
      return button!;
    });
    expect(stop).not.toHaveBeenCalledWith("phone-1");
    fireEvent.click(disconnect);
    await waitFor(() => expect(stop).toHaveBeenCalledWith("phone-1"));
    expect(await screen.findByRole("button", { name: "Pair phone" })).toBeVisible();
  });

  it("discards a QR invitation on cancel and never displays the pairing secret as text", async () => {
    vi.spyOn(backend, "tvInvitePhone").mockResolvedValue({ id: "phone-2", url: "http://192.168.1.2:4500/#secret" });
    vi.spyOn(backend, "tvPhoneStatus").mockResolvedValue({ state: "scanning", seconds: 61 });
    const stop = vi.spyOn(backend, "tvDisconnectPhone");
    await start("/settings/interface");
    fireEvent.click(await screen.findByRole("button", { name: "Pair phone" }));
    expect(await screen.findByText("Code expires in 61 s")).toBeInTheDocument();
    expect(screen.queryByText(/#secret/)).toBeNull();
    expect(document.querySelector("dialog svg[viewBox]")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Codes match" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(stop).toHaveBeenCalledWith("phone-2");
  });

  it("can turn off each automatic TV output capability independently", async () => {
    await start("/settings/playback");
    for (const [name, field] of [
      ["Match frame rate", "tv_match_frame_rate"],
      ["Match HDR", "tv_match_hdr"],
      ["Surround sound", "tv_surround"],
    ] as const) {
      const control = await screen.findByRole("switch", { name });
      expect(control).toBeChecked();
      fireEvent.click(control);
      await waitFor(() => expect(useSettings.getState().settings?.playback[field]).toBe(false));
      expect((await backend.getSettings()).playback[field]).toBe(false);
    }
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

  it("waits for the Streams install button without focusing a temporary keyboard field", async () => {
    const offer = await backend.bundledPlugin();
    let finish!: () => void;
    vi.spyOn(backend, "bundledPlugin").mockImplementation(() =>
      new Promise((resolve) => { finish = () => resolve(offer); }));
    const unavailable = vi.spyOn(window, "fetch").mockRejectedValue(new TypeError("offline"));
    await start("/streams");
    await waitFor(() => expect(finish).toBeDefined());
    expect(screen.queryByRole("textbox", { name: "Add-on address" })).toBeNull();
    await act(async () => finish());
    const install = await screen.findByRole("button", { name: "Install" });
    await waitFor(() => expect(install).toHaveFocus());
    unavailable.mockRestore();
  });

  it("uses the remote for both streaming services in Settings and keeps Back on the same tab", async () => {
    await start("/settings/streams");
    const account = await screen.findByRole("button", { name: "Real-Debrid" });
    const addons = screen.getByRole("button", { name: "Stremio add-ons" });
    account.focus();
    press("ArrowDown");
    expect(addons).toHaveFocus();
    for (const [button, name] of [[addons, "Stremio add-ons"], [account, "Real-Debrid"]] as const) {
      button.focus();
      await userEvent.keyboard("{Enter}", { delay: null });
      expect(await screen.findByRole("dialog", { name })).toBeVisible();
      act(() => { expect(goBack()).toBe(true); });
      expect(screen.queryByRole("dialog")).toBeNull();
      expect(at()).toBe("/settings/streams");
    }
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

  const showSegment = (position: number) => {
    const chapters = [
      { title: "Intro", time: 0 }, { title: "Story", time: 65 },
      { title: "Credits", time: 2650 }, { title: "Epilogue", time: 2690 },
    ];
    act(() => usePlayer.setState(({ snapshot }) => ({
      snapshot: { ...snapshot!, position, chapters, duration: 2700 },
    })));
  };

  it.each([
    ["Skip intro", 10, 65, true],
    ["Skip intro", 10, 65, false],
    ["Skip credits", 2660, 2690, true],
    ["Skip credits", 2660, 2690, false],
  ] as const)("OK activates %s at %i through %i (controls visible %s)", async (label, from, to, shown) => {
    await watch();
    if (!shown) act(() => void goBack());
    const command = vi.spyOn(backend, "player");
    showSegment(from);
    const skip = screen.getByRole("button", { name: label });
    if (shown) expect(skip).toHaveFocus();
    await userEvent.keyboard("{Enter}", { delay: null });
    expect(screen.queryByRole("button", { name: label })).toBeNull();
    if (shown) expect(screen.getByRole("button", { name: "Pause" })).toHaveFocus();
    else expect(screen.queryByRole("button", { name: "Pause" })).toBeNull();
    expect(fireEvent.keyDown(document.activeElement!, { key: "Enter", repeat: true })).toBe(false);
    expect(command).toHaveBeenCalledExactlyOnceWith({ type: "seek_to", seconds: to });
    expect(usePlayer.getState().snapshot!.paused).toBe(false);
  });

  it("keeps the viewer's choice when a skip button appears", async () => {
    await watch();
    const forward = screen.getByRole("button", { name: "Forward 10 seconds" });
    forward.focus();
    showSegment(10);
    expect(forward).toHaveFocus();
    const command = vi.spyOn(backend, "player");
    await userEvent.keyboard("{Enter}", { delay: null });
    expect(command).toHaveBeenCalledExactlyOnceWith({ type: "seek_by", seconds: 10 });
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
