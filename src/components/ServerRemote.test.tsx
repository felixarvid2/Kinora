import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import { afterEach, expect, it, vi } from "vitest";
import { backend } from "@/services/backend";
import type { TvSession } from "@/types/api";
import { ServerRemote } from "./ServerRemote";

const server = {id: 5, name: "Den", username: "Ada", url: "https://den", streamMaxHeight: null, createdAt: 123};
const session: TvSession = {
  id: "session", title: "Test episode", receiver: "192.168.0.10", phase: "playing", item: 12, remaining: 1,
  positionMs: 1740000, durationMs: 3000000, buffering: false, paused: false, volume: 64, muted: false, location: null,
};
afterEach(() => vi.restoreAllMocks());

it("rejoins a session without loading, survives an offline sibling and does not stop when closed", async () => {
  vi.spyOn(backend, "remoteServers").mockResolvedValue([{...server,id: 2}, server]);
  vi.spyOn(backend, "tvSessions").mockImplementation(id => id === 5 ? Promise.resolve([session]) : new Promise(() => {}));
  const command = vi.spyOn(backend, "tvControl").mockResolvedValue(true);
  const load = vi.spyOn(backend, "castStart");
  render(<MemoryRouter><ServerRemote /></MemoryRouter>);
  fireEvent.click(await screen.findByRole("button", {name: /TV remote.*Test episode/}));
  expect(await screen.findByRole("dialog")).toHaveTextContent("29:00");
  fireEvent.click(screen.getByRole("button", {name: "Pause"}));
  await waitFor(() => expect(command).toHaveBeenCalledWith(5, session.id, {action: "pause"}));
  fireEvent.click(screen.getByRole("button", {name: "Close"}));
  expect(command).toHaveBeenCalledTimes(1);
  expect(load).not.toHaveBeenCalled();
});

it("keeps updating a rejoined TV while a second server never replies", async () => {
  vi.spyOn(backend, "remoteServers").mockResolvedValue([{...server, id: 2}, server]);
  let elapsed = session.positionMs;
  vi.spyOn(backend, "tvSessions").mockImplementation(id =>
    id === 5 ? Promise.resolve([{...session, positionMs: elapsed}]) : new Promise(() => {}));
  render(<MemoryRouter><ServerRemote /></MemoryRouter>);
  fireEvent.click(await screen.findByRole("button", {name: /TV remote/}));
  expect(await screen.findByRole("dialog")).toHaveTextContent("29:00");
  await waitFor(() => expect(backend.tvSessions).toHaveBeenCalledTimes(4));
  elapsed += 2000;
  await waitFor(() => expect(screen.getByRole("dialog")).toHaveTextContent("29:02"), {timeout: 3000});
  expect(vi.mocked(backend.tvSessions).mock.calls.filter(([id]) => id === 2)).toHaveLength(2);
});

it("offers a new RD+ source at the preserved position", async () => {
  vi.spyOn(backend, "remoteServers").mockResolvedValue([server]);
  vi.spyOn(backend, "tvSessions").mockResolvedValue([{...session, phase: "needs_phone", item: null,
    location: "kinora-stream://v1/org.kinora.open-streams/series/tt1234567/1/1"}]);
  render(<MemoryRouter><ServerRemote /></MemoryRouter>);
  fireEvent.click(await screen.findByRole("button", { name: /TV remote/ }));
  expect(await screen.findByRole("alert")).toHaveTextContent("29:00");
  expect(screen.getByRole("button", {name: "Choose another source"})).toBeEnabled();
});

it("switches real tracks on a rejoined session and preserves the exact skip target", async () => {
  vi.spyOn(backend, "remoteServers").mockResolvedValue([server]);
  const common = { hearingImpaired: false, forced: false, selected: true };
  vi.spyOn(backend, "tvSessions").mockResolvedValue([{ ...session, revision: 3, tracks: [
    { ...common, audio: true, id: 2, language: "en" },
    { ...common, audio: true, id: 3, language: "sv", selected: false },
    { ...common, audio: false, id: 4, language: "sv", hearingImpaired: true },
  ], jumps: [{kind:"intro",start:1720,end:1775.125}] }]);
  const post = vi.spyOn(backend, "tvControl").mockResolvedValue(true);
  render(<MemoryRouter><ServerRemote /></MemoryRouter>);
  fireEvent.click(await screen.findByRole("button", { name: /TV remote/ }));
  fireEvent.change(await screen.findByLabelText("Audio track"), { target: { value: "3" } });
  expect(post).toHaveBeenCalledWith(5, session.id, {action:"track",audio:true,id:3,revision:3});
  expect(screen.getByLabelText("Subtitles")).toHaveTextContent("Swedish · #1 · SDH");
  fireEvent.change(screen.getByLabelText("Subtitles"), { target: { value: "" } });
  expect(post).toHaveBeenCalledWith(5, session.id, {action:"track",audio:false,id:null,revision:3});
  fireEvent.click(screen.getByRole("button", { name: "Skip intro" }));
  expect(post).toHaveBeenCalledWith(5, session.id, {action:"seek",positionMs:1775125});
  await waitFor(() => expect(post).toHaveBeenCalledTimes(3));
});

it("shows encoder contention on the server and the first video segment timing", async () => {
  vi.spyOn(backend, "remoteServers").mockResolvedValue([server]);
  vi.spyOn(backend, "tvSessions").mockResolvedValue([{ ...session, buffering: true,
    encoder: { busy: true, failed: false, firstMs: 1250 } }]);
  render(<MemoryRouter><ServerRemote /></MemoryRouter>);
  fireEvent.click(await screen.findByRole("button", { name: /TV remote/ }));
  fireEvent.click(screen.getByRole("button", { name: /happening with playback/ }));
  expect(screen.getByText("The video encoder is busy")).toBeVisible();
  expect(screen.getByText(/first video segment encoded on the server in 1250 ms/i)).toBeVisible();
});

it("follows the exact handed-off session when two TVs are playing", async () => {
  const { emit } = await import("@/services/mock");
  const { act } = await import("@testing-library/react");
  vi.spyOn(backend, "remoteServers").mockResolvedValue([server]);
  vi.spyOn(backend, "tvSessions").mockResolvedValue([session, { ...session, id: "second", title: "Another title" }]);
  render(<MemoryRouter><ServerRemote /></MemoryRouter>);
  await screen.findByRole("button", { name: /TV remote.*Another title/ });
  act(() => emit("cast-remote", [server.id, "second"]));
  expect(await screen.findByRole("dialog")).toHaveTextContent("Another title");
});

it("only resumes a failed library cast after explicit confirmation", async () => {
  vi.spyOn(backend, "remoteServers").mockResolvedValue([server]);
  vi.spyOn(backend, "tvSessions").mockResolvedValue([{ ...session, phase: "failed", reconnecting: true }]);
  const resume = vi.spyOn(backend, "playRemote").mockResolvedValue({ start: 1740 } as Awaited<ReturnType<typeof backend.playRemote>>);
  render(<MemoryRouter><ServerRemote /></MemoryRouter>);
  fireEvent.click(await screen.findByRole("button", { name: /TV remote/ }));
  const button = screen.getByRole("button", { name: "Continue on this device" });
  expect(button).toBeDisabled();
  expect(resume).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("switch", { name: /TV has stopped/ }));
  fireEvent.click(button);
  await waitFor(() => expect(resume).toHaveBeenCalledWith(5, [12], 0, ["Test episode"]));
});
