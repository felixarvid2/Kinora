import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router";
import { afterEach, expect, it, vi } from "vitest";
import { backend } from "@/services/backend";
import { resetMock } from "@/services/mock";
import { defaults, playPreferences } from "@/services/playPreferences";
import { beginHealth, localMilestone } from "@/services/playbackHealth";
import { countFailure, diagnosticSnapshot, measureStartup, setMeasuring } from "@/services/startupTimes";
import { useSettings } from "@/stores/settings";
import { SettingsPage } from "./Settings";

afterEach(() => {
  setMeasuring(false);
  vi.restoreAllMocks();
  localStorage.clear();
});

async function settings(tab: string) {
  resetMock();
  await useSettings.getState().load();
  return render(<MemoryRouter initialEntries={["/settings/" + tab]}>
    <Routes><Route path="/settings/:tab" element={<SettingsPage />} /></Routes>
  </MemoryRouter>);
}

it("keeps Real-Debrid and Stremio together in Settings without opening a service on entry", async () => {
  const files = vi.spyOn(backend, "debridTorrents").mockResolvedValue([]);
  const installed = vi.spyOn(backend, "stremioList").mockResolvedValue([]);
  vi.spyOn(backend, "debridConnected").mockResolvedValue(true);
  vi.spyOn(backend, "debridProvider").mockResolvedValue("off");
  await settings("interface");
  const tab = screen.getByRole("link", { name: "Streams" });
  fireEvent.click(tab);
  expect(tab).toHaveAttribute("aria-current", "page");
  expect(await screen.findByText("Connected · My torrents and RD+ settings")).toBeVisible();
  expect(files).not.toHaveBeenCalled();
  expect(installed).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Real-Debrid" }));
  await screen.findByRole("button", { name: "Enable RD+" });
  expect(files).toHaveBeenCalledTimes(1);
  fireEvent.click(screen.getByRole("button", { name: "Close" }));
  fireEvent.click(screen.getByRole("button", { name: "Stremio add-ons" }));
  await screen.findByRole("button", { name: "Enable Torrentio with Real-Debrid" });
  expect(installed).toHaveBeenCalledTimes(1);
});

it("exports an opt-in report with counters only and clears it when measurement stops", async () => {
  const save = vi.spyOn(backend, "exportDiagnostics").mockResolvedValue();
  await settings("about");
  const toggle = screen.getByRole("switch", { name: "Measure stream and Cast startup" });
  expect(screen.queryByRole("button", { name: /Save anonymous diagnostics/ })).toBeNull();
  fireEvent.click(toggle);
  act(() => {
    beginHealth("local");
    measureStartup("HTTPS")();
    countFailure("sourceUnavailable");
  });
  fireEvent.click(screen.getByRole("button", { name: /Review anonymous diagnostics/ }));
  expect(save).not.toHaveBeenCalled();
  expect(screen.getByRole("dialog")).not.toHaveTextContent("(browser preview)");
  expect(screen.getByRole("dialog")).toHaveTextContent('"sourceUnavailable": 1');
  expect(screen.getByRole("dialog")).toHaveTextContent("Opening media");
  act(() => {
    localMilestone("loaded");
    countFailure("sourceUnavailable");
  });
  expect(screen.getByRole("dialog")).not.toHaveTextContent("Media opened");
  fireEvent.click(screen.getByRole("button", { name: /Save anonymous diagnostics/ }));
  await waitFor(() => expect(save).toHaveBeenCalledWith(
    expect.stringMatching(/^kinora-diagnostics-.*\.json$/),
    { startup: [{ category: "HTTPS", ms: expect.any(Number) }], cast: [], failures: { sourceUnavailable: 1 },
      timeline: [{ event: "play", ms: 0 }, { event: "open", ms: expect.any(Number) }] },
  ));
  fireEvent.click(toggle);
  expect(screen.queryByRole("button", { name: /Save anonymous diagnostics/ })).toBeNull();
  expect(diagnosticSnapshot()).toEqual({ startup: [], cast: [], failures: {} });
});

it("persists one-tap preferences and honours retry and learning opt-outs", async () => {
  const current = await settings("playback");
  expect(playPreferences()).toEqual(defaults);
  const select = (name: string, value: string) =>
    fireEvent.change(screen.getByRole("combobox", { name }), { target: { value } });
  select("Source preference", "cloudOnly");
  select("Preferred resolution", "720");
  select("Maximum reported file size", "2");
  select("Preferred video format", "vision");
  select("Preferred sound", "surround");
  fireEvent.click(screen.getByRole("switch", { name: "Try another matching source" }));
  fireEvent.click(screen.getByRole("switch", { name: "Learn from successful starts" }));
  expect(playPreferences()).toEqual({ ...defaults, delivery: "cloudOnly", resolution: "720", maxGiB: "2",
    display: "vision", sound: "surround", retry: false, learn: false });
  current.unmount();
  await settings("playback");
  expect(screen.getByRole("combobox", { name: "Source preference" })).toHaveValue("cloudOnly");
  expect(screen.getByRole("switch", { name: "Try another matching source" })).toHaveAttribute("aria-checked", "false");
});
