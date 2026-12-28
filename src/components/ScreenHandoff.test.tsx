import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { backend } from "@/services/backend";
import { emit } from "@/services/mock";
import { chooseSync, useSyncStatus } from "@/services/catalogueSync";
import type { PlaybackSnapshot } from "@/types/api";
import { ScreenHandoff, SyncConflicts } from "./ScreenHandoff";

const server = { id: 2, name: "Home", username: "Ada", url: "https://kinora.test", streamMaxHeight: null, createdAt: 1 };
const root = "kinora-stream://v1/org.kinora.open-streams/series/tt1234567";
const location = root + "/1/2";
const snapshot = { location, paused: false, position: 720 } as PlaybackSnapshot;
const local = { location, positionMs: 720000, durationMs: null, updatedAt: 100, completed: false };
const conflict = { local, remote: { ...local, positionMs: 1740000 } };

afterEach(() => {
  chooseSync(server, false);
  vi.restoreAllMocks();
});

it("waits for the saved pause of this episode before sending the position", async () => {
  chooseSync(server, true);
  vi.spyOn(backend, "remoteServers").mockResolvedValue([server]);
  const sync = vi.spyOn(backend, "syncCatalogue").mockResolvedValue({ changed: 0, conflicts: [] });
  const control = vi.spyOn(backend, "player").mockResolvedValue(undefined);
  vi.spyOn(backend, "playerState").mockResolvedValue({ ...snapshot, paused: true });
  render(<ScreenHandoff s={snapshot} />);
  fireEvent.click(screen.getByLabelText("Continue on another screen"));
  await waitFor(() => expect(control).toHaveBeenCalledWith({ type: "pause" }));
  emit("player://paused-checkpoint", root + "/1/1");
  expect(sync).not.toHaveBeenCalled();
  emit("player://paused-checkpoint", location);
  await waitFor(() => expect(sync).toHaveBeenCalledTimes(1));
});

it("keeps private playback out of sync and retries an already paused server item directly", async () => {
  const send = vi.spyOn(backend, "sendServerPosition").mockResolvedValue(true);
  const { rerender } = render(<ScreenHandoff s={snapshot} />);
  expect(screen.queryByRole("button")).toBeNull();
  rerender(<ScreenHandoff s={{ ...snapshot, location: "https://other.test/video.mp4" }} />);
  expect(screen.queryByRole("button")).toBeNull();
  const url = server.url + "/api/items/1/stream";
  rerender(<ScreenHandoff s={{ ...snapshot, location: url, paused: true }} />);
  fireEvent.click(screen.getByLabelText("Continue on another screen"));
  expect(send).toHaveBeenCalledWith(url);
});

it.each([true, false])("shows the two positions and sends the exact decision (local %s)", async keep_local => {
  chooseSync(server, true);
  vi.spyOn(backend, "remoteServers").mockResolvedValue([server]);
  vi.spyOn(backend, "streamActivity").mockResolvedValue({
    catalogue: [{ location: root, title: "Test show", year: null, poster: null, episodes: [] }], playback: [],
  });
  const sync = vi.spyOn(backend, "syncCatalogue").mockResolvedValue({ changed: 1, conflicts: [] });
  useSyncStatus.setState({ conflicts: [conflict], show: true });
  render(<SyncConflicts />);
  expect(await screen.findByText(/Test show.*S01E02/)).toBeInTheDocument();
  expect(screen.getByText(/12:00/)).toBeInTheDocument();
  expect(screen.getByText(/29:00/)).toBeInTheDocument();
  fireEvent.click(screen.getByText(keep_local ? /12:00/ : /29:00/));
  await waitFor(() => expect(sync).toHaveBeenCalledWith(server.id, { conflict, keep_local }));
  expect(useSyncStatus.getState().conflicts).toEqual([]);
});
