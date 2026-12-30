// Settings → Shortcuts lists exactly the keys the app reacts to. The list is
// read from the page, and the keys are found by pressing every one of them
// while a film plays.

import { act, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { keyLabel, keyOf } from "@/lib/shortcuts";
import { mockCall } from "@/services/mock";
import { isActive, usePlayer } from "@/stores/player";
import { renderApp, resetStores, settleRoute } from "@/test/app";

const NAMED = [
  "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "PageUp", "PageDown", "Home", "End", "Insert", "Delete", "Backspace", "Escape", "Enter", "Tab",
  "MediaPlayPause", "MediaTrackNext", "MediaTrackPrevious", "MediaStop", ...Array.from({ length: 12 }, (_, i) => `F${i + 1}`),
];
const PRINTABLE = [...Array.from({ length: 95 }, (_, i) => String.fromCharCode(32 + i)), ..."åäöéü§½€"].filter((c) => c === c.toLowerCase());

function press(key: string, init: KeyboardEventInit = {}, target: Element = document.body): boolean {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init });
  act(() => void target.dispatchEvent(event));
  return event.defaultPrevented;
}

async function playing(path: string) {
  await mockCall("player_open", { location: "/media/films/Harbour Lights (2019).mkv", resume: false });
  const view = renderApp(path);
  await settleRoute();
  await waitFor(() => expect(isActive(usePlayer.getState().snapshot)).toBe(true));
  return view;
}

beforeEach(() => {
  resetStores();
  vi.spyOn(window, "prompt").mockReturnValue(null);
});

describe("keyboard shortcuts", () => {
  it("are the same in Settings and in the app", async () => {
    await playing("/settings/shortcuts");
    const main = screen.getByRole("main");
    await waitFor(() => expect(main.querySelectorAll("kbd").length).toBeGreaterThan(10));
    const listed = Array.from(main.querySelectorAll("kbd"), (k) => k.textContent!);

    const handled: string[] = [];
    // Some shortcuts, such as a screenshot, finish asynchronously.
    await act(async () => {
      for (const key of [...NAMED, ...PRINTABLE]) {
        if (press(key)) handled.push(keyLabel(key));
        if (press(key, { ctrlKey: true })) handled.push(keyLabel(`Ctrl+${key}`));
      }
    });
    expect(new Set(listed).size, "a key is listed twice").toBe(listed.length);
    expect(handled.sort()).toEqual(listed.sort());
  });

  it("opens the search box, also from a text field with Ctrl+K", async () => {
    await playing("/search");
    const box = screen.getByRole("searchbox", { name: "Search all libraries" });
    press("/");
    expect(box).toHaveFocus();
    expect(press("/", {}, box), "a slash can be typed").toBe(false);
    expect(press(" ", {}, box), "a space can be typed").toBe(false);
    expect(press("k", { ctrlKey: true }, box)).toBe(true);
  });

  it("seeks once with the arrow keys on the seek bar", async () => {
    await playing("/player");
    // The native snapshot can become active before the controls finish
    // mounting. Type on the visible seek bar, never on a bare document.
    const [seek] = await screen.findAllByRole("slider", { name: "Seek" });
    await act(() => mockCall("player_command", { command: { type: "pause" } }));
    await act(() => mockCall("player_command", { command: { type: "seek_to", seconds: 100 } }));
    press("ArrowRight", {}, seek);
    await waitFor(() => expect(usePlayer.getState().snapshot?.position).toBe(110));
  });

  it("reads the keys a Swedish keyboard types with AltGr", () => {
    // Windows reports AltGr as Ctrl and Alt together.
    expect(keyOf({ key: "[", ctrlKey: true, metaKey: false, altKey: true })).toBe("[");
    expect(keyOf({ key: "k", ctrlKey: true, metaKey: false, altKey: false })).toBe("Ctrl+k");
  });
});
