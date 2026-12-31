import { fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { backend } from "@/services/backend";
import { mockCall } from "@/services/mock";
import { renderApp, resetStores, settleRoute } from "@/test/app";
import { useSettings } from "@/stores/settings";

beforeEach(async () => {
  resetStores();
  await mockCall("player_open", { location: "/films/Film.mkv", resume: false });
  await mockCall("player_command", { command: {type: "pause"} });
});
afterEach(() => { vi.restoreAllMocks(); resetStores(); });

it("can add a different subtitle in the player and change listening mode without a reload", async () => {
  const cmd = vi.spyOn(backend, "player");
  renderApp("/player");
  await settleRoute();
  fireEvent.click(await screen.findByRole("button", { name: "Subtitles" }));
  const second = await screen.findByLabelText("Second subtitle");
  expect(second).toHaveTextContent("Swedish");
  expect(second).not.toHaveTextContent("English");
  fireEvent.change(second, { target: { value: "2" } });
  await waitFor(() => expect(cmd).toHaveBeenCalledWith({type: "set_secondary_subtitle_track", id: 2}));
  fireEvent.click(screen.getByRole("button", { name: "Audio track" }));
  fireEvent.change(await screen.findByRole("combobox", { name: "Listening mode" }), {target:{value:"night"}});
  await waitFor(() => expect(useSettings.getState().settings?.playback.audio_mode).toBe("night"));
  expect((await backend.playerState())?.secondarySubtitleTrack).toBe(2);
});

it("persists background, position and choice of dialogue mode in settings", async () => {
  const page = renderApp("/settings/subtitles");
  await settleRoute();
  fireEvent.change(await screen.findByLabelText("Subtitle position"), { target: {value:"15"} });
  await waitFor(() => expect(useSettings.getState().settings?.subtitles.position).toBe(15));
  fireEvent.change(screen.getByLabelText("Background opacity"), { target: {value:"75"} });
  await waitFor(() => expect(useSettings.getState().settings?.subtitles.background_opacity).toBe(75));
  expect(screen.getByText("Subtitle preview")).toBeVisible();
  fireEvent.click(screen.getByRole("switch", {name: "Search all enabled providers"}));
  await waitFor(() => expect(useSettings.getState().settings?.subtitles.providers).toEqual([]));
  page.unmount();
  renderApp("/settings/playback");
  fireEvent.change(await screen.findByLabelText("Listening mode"), { target: {value:"dialogue"} });
  await waitFor(() => expect(useSettings.getState().settings?.playback.audio_mode).toBe("dialogue"));
  expect(await backend.getSettings()).toMatchObject({
    playback: {audio_mode: "dialogue"}, subtitles: {position: 15, background_opacity: 75},
  });
});
