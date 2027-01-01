import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { goBack } from "@/lib/back";
import { backend, PLAYER_STATE_EVENT } from "@/services/backend";
import { emit, mockCall } from "@/services/mock";
import { renderApp, resetStores } from "@/test/app";
import type { ResumeReview } from "@/types/api";

const review: ResumeReview = {
  id: 8, saved: 1740, previousDuration: 3600, duration: 3000, suggested: 1450,
};

afterEach(() => vi.restoreAllMocks());

async function show(value = review) {
  resetStores();
  await mockCall("player_open", { location: "kinora-stream://v1/demo/series/123/1/1", resume: false });
  await mockCall("player_command", { command: { type: "pause" } });
  const state = { ...(await backend.playerState())!, resumeReview: value };
  vi.spyOn(backend, "playerState").mockResolvedValue(state);
  const player = vi.spyOn(backend, "player").mockResolvedValue();
  renderApp("/player");
  await screen.findByRole("dialog", { name: "Choose where to resume" });
  return { player, state };
}

it("compares durations and only sends the chosen time after confirmation", async () => {
  const { player } = await show();
  expect(screen.getByText("This version is 10:00 shorter.")).toBeVisible();
  expect(screen.getByText(/You watched 29:00 of 1:00:00/)).toBeVisible();
  fireEvent.click(screen.getByText("Saved · 29:00"));
  fireEvent.click(screen.getByText("−10 s"));
  const slider = screen.getByRole("slider", { name: "Resume position" });
  expect(slider).toHaveValue("1730");
  fireEvent.click(screen.getByText("Suggested · 24:10"));
  expect(slider).toHaveValue("1450");
  fireEvent.change(slider, { target: { value: "1527" } });
  fireEvent.keyDown(window, { key: " ", code: "Space" });
  expect(player).not.toHaveBeenCalled();
  fireEvent.click(screen.getByText("Continue at 25:27"));
  expect(player).toHaveBeenCalledExactlyOnceWith({ type: "resolve_resume", id: 8, seconds: 1527 });
});

it("hides an impossible saved time and handles Android back as a cancellation", async () => {
  const { player } = await show({ ...review, duration: 1200, suggested: 580 });
  expect(screen.queryByText("Saved · 29:00")).toBeNull();
  act(() => { expect(goBack()).toBe(true); });
  expect(player).toHaveBeenCalledExactlyOnceWith({ type: "resolve_resume", id: 8, seconds: null });
});

it("discards edits when a different load arrives and permits retry after a seek error", async () => {
  const { player, state } = await show();
  fireEvent.click(screen.getByText("+10 s"));
  act(() => emit(PLAYER_STATE_EVENT, { ...state, resumeReview: { ...review, id: 9, duration: 4200, suggested: 2030 } }));
  expect(screen.getByText("This version is 10:00 longer.")).toBeVisible();
  player.mockRejectedValueOnce(new Error("seek failed"));
  fireEvent.click(screen.getByText("Continue at 33:50"));
  await screen.findByText(/Could not change the position/);
  fireEvent.click(screen.getByText("Cancel"));
  await waitFor(() => expect(player).toHaveBeenLastCalledWith({ type: "resolve_resume", id: 9, seconds: null }));
});

it("compares nearby scenes without changing the saved time or moving playback", async () => {
  const sample = vi.spyOn(backend, "playbackSample").mockResolvedValue(new Uint8Array([255, 216]).buffer);
  const { player } = await show({ ...review, duration: 3600, suggested: 1740, editionChanged: true });
  expect(screen.getByText("This file is a different edition.")).toBeVisible();
  expect(sample).not.toHaveBeenCalled();
  fireEvent.click(screen.getByText("Preview scene"));
  fireEvent.click(screen.getByText("+10 s"));
  await waitFor(() => expect(sample).toHaveBeenCalledWith(expect.any(String), { kind: "scene", review: 8, seconds: 1750 }));
  expect(player).not.toHaveBeenCalled();
  fireEvent.click(screen.getByText("Cancel"));
  expect(player).toHaveBeenCalledExactlyOnceWith({ type: "resolve_resume", id: 8, seconds: null });
});
