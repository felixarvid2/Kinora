import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { MemoryRouter } from "react-router";
import * as bridge from "@/services/backend";
import { IncomingScreen } from "./IncomingScreen";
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
  await waitFor(() => expect(send).toHaveBeenCalledWith(url));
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

it("lists only compatible screens and leaves playback alone when the picker closes", async () => {
  chooseSync(server, true);
  vi.spyOn(backend, "remoteServers").mockResolvedValue([server]);
  const control = vi.spyOn(backend, "player");
  vi.spyOn(backend, "screenExchange").mockResolvedValue({ incoming: null, screens: [
    { ticket: "one", device: "livingRoomTv", catalogue: true },
    { ticket: "two", device: "linux", catalogue: false },
  ] });
  render(<ScreenHandoff s={snapshot} />);
  fireEvent.click(screen.getByLabelText("Continue on another screen"));
  expect(await screen.findByText("Living room TV")).toBeInTheDocument();
  expect(screen.queryByText("Linux computer")).toBeNull();
  expect(screen.getByText("Send position only")).toBeInTheDocument();
  fireEvent.click(screen.getByLabelText("Close"));
  expect(control).not.toHaveBeenCalled();
});

it("shows the account and episode and never opens a source on decline", async () => {
  chooseSync(server, true);
  vi.spyOn(bridge, "inTauri").mockReturnValue(true);
  vi.spyOn(backend, "remoteServers").mockResolvedValue([server]);
  vi.spyOn(backend, "streamActivity").mockResolvedValue({
    catalogue: [{ location: root, title: "Test show", year: null, poster: null, episodes: [] }], playback: [],
  });
  const stage = vi.spyOn(backend, "screenStage");
  const request = vi.spyOn(backend, "screenExchange").mockResolvedValue({
    screens: [], incoming: { id: "request", phase: "offered", device: "androidTv",
      media: { catalogue: location, edition: 0, paused: false, positionMs: 720000, durationMs: 3000000,
        audio: null, subtitle: null, secondary: null, audioDelayMs: 0, subtitleDelayMs: 0 } },
  });
  render(<MemoryRouter><IncomingScreen active={false} /></MemoryRouter>);
  expect(await screen.findByText(/Test show.*S01E02.*12:00/)).toBeInTheDocument();
  expect(screen.getByText(/Android TV.*Home.*Ada/)).toBeInTheDocument();
  fireEvent.click(screen.getByText("Decline"));
  expect(request).toHaveBeenLastCalledWith(server, { action: "cancel", id: "request" });
  expect(stage).not.toHaveBeenCalled();
});
