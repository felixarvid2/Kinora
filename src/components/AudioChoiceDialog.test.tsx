import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { goBack } from "@/lib/back";
import { backend } from "@/services/backend";
import { rememberTrack } from "@/services/seriesTracks";
import { playCatalogueStream, usePlayer } from "@/stores/player";
import { renderApp, resetStores } from "@/test/app";

afterEach(() => {
  localStorage.clear();
  vi.restoreAllMocks();
});

const location = "kinora-stream://v1/demo/movie/example";

async function openReplacement() {
  resetStores();
  await backend.playStream(location, "https://example.test/first.mp4", "Film");
  const original = (await backend.playerState())!;
  const tracks = original.tracks.map((t) => ({ ...t, language: "swe", title: "Svenska" }));
  rememberTrack({ ...original, tracks }, { type: "set_audio_track", id: 1 });
  await backend.player({ type: "stop" });
  renderApp("/player");
  await waitFor(() => expect(usePlayer.getState().queue).not.toBeNull());
  const open = vi.spyOn(backend, "playStream");
  const player = vi.spyOn(backend, "player");
  await act(async () => {
    await playCatalogueStream({
      location, source: "https://example.test/other.mp4", title: "Film", images: [],
      filename: "other.mp4", quality: "1080p", kind: "direct", torrent: false, year: null,
    }, new AbortController().signal);
  });
  await screen.findByRole("dialog", { name: "Choose an audio track" });
  expect(open.mock.calls[0]?.[5]).toBe(true);
  expect(screen.getByText(/your Swedish audio track/)).toBeVisible();
  expect(usePlayer.getState().snapshot?.paused).toBe(true);
  return player;
}

it("lists the actual tracks and waits for a decision after replacing a saved film", async () => {
  const player = await openReplacement();
  expect(screen.getByRole("button", { name: /English.*Commentary/ })).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: /English.*Surround/ }));
  await waitFor(() => expect(player).toHaveBeenLastCalledWith({ type: "play" }));
  expect(player).toHaveBeenCalledWith({ type: "set_audio_track", id: 1 });
  expect(usePlayer.getState().audioReview).toBeUndefined();
});

it("Android back dismisses the choice and keeps the file paused", async () => {
  const player = await openReplacement();
  act(() => { expect(goBack()).toBe(true); });
  expect(usePlayer.getState().audioReview).toBeUndefined();
  expect(usePlayer.getState().snapshot?.paused).toBe(true);
  expect(player).not.toHaveBeenCalledWith({ type: "play" });
});

it("waits for a decision if a replacement lacks the requested forced subtitle", async () => {
  resetStores();
  await backend.playStream(location, "https://example.test/first.mp4", "Film");
  const original = (await backend.playerState())!;
  const sub = original.tracks.find(track => track.kind === "subtitle")!;
  rememberTrack({ ...original, tracks: [{ ...sub, language: "sv", forced: true }] },
    { type: "set_subtitle_track", id: sub.id });
  await backend.player({ type: "stop" });
  renderApp("/player");
  await waitFor(() => expect(usePlayer.getState().queue).not.toBeNull());
  const player = vi.spyOn(backend, "player");
  await act(async () => {
    await playCatalogueStream({
      location, source: "https://example.test/other.mp4", title: "Film", images: [],
      filename: "other.mp4", quality: "1080p", kind: "direct", torrent: false, year: null,
    }, new AbortController().signal);
  });
  const dialog = await screen.findByRole("dialog", { name: "Choose a subtitle track" });
  expect(dialog).toHaveTextContent("No matching Swedish subtitle variant");
  expect(player).not.toHaveBeenCalledWith({ type: "play" });
  fireEvent.click(screen.getByRole("button", { name: "Off" }));
  await waitFor(() => expect(player).toHaveBeenLastCalledWith({ type: "play" }));
  expect(player).toHaveBeenCalledWith({ type: "set_subtitle_track", id: null });
});
