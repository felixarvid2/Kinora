import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router";
import { afterEach, expect, it, vi } from "vitest";
import * as services from "@/services/backend";
import { useOpenHistory } from "@/hooks/useOpenHistory";
import { usePlayer } from "@/stores/player";
import { StreamConnections } from "./StreamConnections";

const { backend } = services;
const location = "kinora-stream://v1/real-debrid/movie/ABC.7";
const files = [
  { id: 1, path: "/Readme.txt", bytes: 42, selected: 1 },
  { id: 2, path: "/Show/Other.mkv", bytes: 100, selected: 0 },
  { id: 7, path: "/Show/Film.mp4", bytes: 200, selected: 1 },
];

function History() {
  const open = useOpenHistory();
  return <button onClick={() => void open(location)}>Resume</button>;
}

async function setup(connected = false) {
  vi.spyOn(services, "inTauri").mockReturnValue(true);
  vi.spyOn(backend, "debridConnected").mockResolvedValue(connected);
  vi.spyOn(backend, "debridTorrents").mockResolvedValue([
    { id: "ABC", filename: "Example", status: "downloaded", progress: 100 },
  ]);
  const user = userEvent.setup();
  render(<MemoryRouter><Routes>
    <Route path="/" element={<StreamConnections />} />
    <Route path="/player" element={<History />} />
  </Routes></MemoryRouter>);
  await user.click(screen.getByRole("button", { name: "Real-Debrid" }));
  return user;
}

afterEach(() => vi.restoreAllMocks());

it("returns from connecting Real-Debrid to Torrentio without enabling it on the user's behalf", async () => {
  vi.spyOn(services, "inTauri").mockReturnValue(true);
  vi.spyOn(backend, "debridConnected").mockResolvedValue(false);
  const connect = vi.spyOn(backend, "debridConnect").mockResolvedValue(undefined);
  const enable = vi.spyOn(backend, "stremioInstall");
  const user = userEvent.setup();
  render(<MemoryRouter><StreamConnections /></MemoryRouter>);
  await user.click(screen.getByRole("button", { name: "Stremio add-ons" }));
  await user.click(await screen.findByRole("button", { name: "Connect Real-Debrid" }));
  await user.type(await screen.findByLabelText("Real-Debrid API token"), "fake-token");
  await user.click(screen.getByRole("button", { name: "Connect" }));
  expect(connect).toHaveBeenCalledWith("fake-token");
  await screen.findByRole("button", { name: "Enable Torrentio with Real-Debrid" });
  expect(enable).not.toHaveBeenCalled();
  expect(screen.queryByLabelText("Real-Debrid API token")).toBeNull();
});

it("opens the account in Settings if the original cloud file cannot be reopened", async () => {
  vi.spyOn(services, "inTauri").mockReturnValue(true);
  vi.spyOn(backend, "debridConnected").mockResolvedValue(false);
  vi.spyOn(backend, "debridPlay").mockRejectedValue(new Error("rd_auth"));
  const user = userEvent.setup();
  render(<MemoryRouter><Routes>
    <Route path="/" element={<History />} />
    <Route path="/settings/streams" element={<StreamConnections />} />
  </Routes></MemoryRouter>);
  await user.click(screen.getByRole("button", { name: "Resume" }));
  expect(await screen.findByLabelText("Real-Debrid API token")).toBeVisible();
});

it("clears rejected credentials, connects and removes the key on disconnect", async () => {
  const connect = vi.spyOn(backend, "debridConnect").mockRejectedValueOnce(new Error("rd_auth")).mockResolvedValue(undefined);
  const disconnect = vi.spyOn(backend, "debridDisconnect").mockResolvedValue(undefined);
  const user = await setup();
  const field = await screen.findByLabelText("Real-Debrid API token");
  expect(field).toHaveAttribute("type", "password");
  await user.type(field, "fake-password");
  await user.click(screen.getByRole("button", { name: "Connect" }));
  expect(await screen.findByRole("alert")).toHaveTextContent("Check your Real-Debrid API token");
  expect(field).toHaveValue("");
  await user.type(field, " fake-password ");
  await user.click(screen.getByRole("button", { name: "Connect" }));
  await screen.findByText("Example");
  expect(connect).toHaveBeenLastCalledWith("fake-password");
  expect(JSON.stringify(localStorage)).not.toContain("fake-password");
  await user.click(screen.getByRole("button", { name: "Disconnect Real-Debrid" }));
  expect(disconnect).toHaveBeenCalledOnce();
  expect(await screen.findByLabelText("Real-Debrid API token")).toHaveValue("");
});

it("plays selected videos only and resolves the same file again from history", async () => {
  vi.spyOn(backend, "debridInfo").mockResolvedValue({ files, status: "downloaded", progress: 100 });
  const play = vi.spyOn(backend, "debridPlay");
  const user = await setup(true);
  await user.click(await screen.findByText("Example"));
  await screen.findByText("Film.mp4");
  expect(screen.queryByText("Other.mkv")).toBeNull();
  expect(screen.queryByText("Readme.txt")).toBeNull();
  await user.click(screen.getByText("Film.mp4"));
  await user.click(await screen.findByText("Resume"));
  expect(play).toHaveBeenCalledTimes(2);
  expect(play).toHaveBeenLastCalledWith("ABC", 7, location, "Film.mp4", undefined, expect.any(AbortSignal));
  expect(usePlayer.getState().queue?.entries[0]?.location).toBe(location);
});

it("selects a cloud file and reports pending progress without playing it", async () => {
  vi.spyOn(backend, "debridInfo")
    .mockResolvedValueOnce({ files, status: "waiting_files_selection", progress: 0 })
    .mockResolvedValue({ files, status: "downloading", progress: 37 });
  const select = vi.spyOn(backend, "debridSelect").mockResolvedValue(undefined);
  const play = vi.spyOn(backend, "debridPlay");
  const user = await setup(true);
  await user.click(await screen.findByText("Example"));
  await user.click(await screen.findByText("Other.mkv"));
  await screen.findByText("Downloading · 37%");
  expect(select).toHaveBeenCalledWith("ABC", 2);
  expect(play).not.toHaveBeenCalled();
});

it("cancels a slow cloud link when the viewer closes the dialog", async () => {
  vi.spyOn(backend, "debridInfo").mockResolvedValue({ files, status: "downloaded", progress: 100 });
  const play = vi.spyOn(backend, "debridPlay").mockImplementation((_id, _file, _location, _name, _previous, signal) =>
    new Promise((_, reject) => signal?.addEventListener("abort", () => reject(new Error("rd_cancelled")))));
  const user = await setup(true);
  await user.click(await screen.findByText("Example"));
  await user.click(await screen.findByText("Film.mp4"));
  await user.click(screen.getByRole("button", { name: "Close" }));
  expect(play.mock.calls[0]?.[5]?.aborted).toBe(true);
  expect(screen.queryByText("Resume")).toBeNull();
});

it("keeps the file picker open and reports access denial before opening the player", async () => {
  vi.spyOn(backend, "debridInfo").mockResolvedValue({ files, status: "downloaded", progress: 100 });
  vi.spyOn(backend, "debridPlay").mockRejectedValue(new Error("rd_access"));
  const user = await setup(true);
  await user.click(await screen.findByText("Example"));
  await user.click(await screen.findByText("Film.mp4"));
  expect(await screen.findByRole("alert")).toHaveTextContent("Real-Debrid denied access");
  expect(screen.getByRole("button", { name: /Film\.mp4/ })).toBeEnabled();
  expect(screen.queryByText("Resume")).toBeNull();
});

it("enables StremThru without a DMM key, switches with a key and clears the field", async () => {
  const configure = vi.spyOn(backend, "debridConfigure").mockResolvedValue(undefined);
  const user = await setup(true);
  await user.click(await screen.findByRole("button", { name: "Enable RD+" }));
  expect(configure).toHaveBeenLastCalledWith(true, undefined);
  await user.click(await screen.findByText("RD+ · StremThru"));
  const field = screen.getByLabelText("Debrid Media Manager API key (optional)");
  expect(field).toHaveAttribute("type", "password");
  await user.type(field, "fake-dmm-key");
  await user.click(screen.getByRole("button", { name: "Save RD+" }));
  expect(configure).toHaveBeenLastCalledWith(true, "fake-dmm-key");
  await screen.findByText("RD+ · Debrid Media Manager");
  expect(field).toHaveValue("");
  expect(JSON.stringify(localStorage)).not.toContain("fake-dmm-key");
  await user.click(screen.getByRole("button", { name: "Save RD+" }));
  expect(configure).toHaveBeenLastCalledWith(true, undefined);
  await screen.findByText("RD+ · StremThru");
  await user.click(screen.getByRole("button", { name: "Disable RD+" }));
  expect(configure).toHaveBeenLastCalledWith(false, undefined);
  await screen.findByText("RD+ · Off");
});

it("keeps an invalid DMM key out of the form without changing the configured provider", async () => {
  vi.spyOn(backend, "debridProvider").mockResolvedValue("dmm");
  const save = vi.spyOn(backend, "debridConfigure").mockRejectedValue(new Error("rd_plus_auth"));
  const user = await setup(true);
  await user.click(await screen.findByText("RD+ · Debrid Media Manager"));
  const field = screen.getByLabelText("Debrid Media Manager API key (optional)");
  await user.type(field, "invalid");
  await user.click(screen.getByRole("button", { name: "Save RD+" }));
  expect(await screen.findByRole("alert")).toHaveTextContent("Check your DMM API key");
  expect(save).toHaveBeenCalledOnce();
  expect(field).toHaveValue("");
  expect(screen.getByText("RD+ · Debrid Media Manager")).toBeVisible();
});
