import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { setMeasuring, startupTimes } from "@/services/startupTimes";
import { backend } from "@/services/backend";
import { emit, mockCall } from "@/services/mock";
import { renderApp, resetStores, settleRoute } from "@/test/app";

const location = "http://127.0.0.1:39100/t/secret/1/0/Archive.mp4";

beforeEach(async () => {
  localStorage.removeItem("kinora.cast.quality");
  localStorage.removeItem("kinora.cast.receivers");
  resetStores();
  await mockCall("player_open", { location, resume: false });
  await mockCall("player_command", { command: { type: "pause" } });
});

afterEach(() => vi.restoreAllMocks());

async function waitForCastDialogToClose() {
  await waitFor(() => expect(screen.queryByRole("heading", { name: "Cast to Chromecast" })).toBeNull());
}

it("shows the selected track and sends the current movie and receiver to Kinora", async () => {
  const tv = { name: "Living room", address: "192.168.10.2" };
  const discover = vi.spyOn(backend, "castDevices").mockResolvedValue([tv]);
  const start = vi.spyOn(backend, "castStart").mockResolvedValue();
  renderApp("/player");
  await settleRoute();
  const button = await screen.findByRole("button", { name: "Cast to Chromecast" });
  expect(discover).not.toHaveBeenCalled();
  fireEvent.click(button);
  expect(await screen.findByText(/Subtitles on TV · .*SUBRIP/)).toBeInTheDocument();
  fireEvent.click(await screen.findByRole("button", { name: /Living room/ }));
  await waitFor(() => expect(start).toHaveBeenCalledWith(tv, location, "auto"));
  await waitFor(() => expect(screen.queryByText("Living room")).toBeNull());
});

it("allows a manual address when multicast is blocked and shows load failures", async () => {
  vi.spyOn(backend, "castDevices").mockResolvedValue([]);
  vi.spyOn(backend, "castStart").mockRejectedValue(new Error("Cannot convert subtitles"));
  renderApp("/player");
  fireEvent.click(await screen.findByRole("button", { name: "Cast to Chromecast" }));
  await screen.findByText(/No Chromecast found/);
  fireEvent.change(screen.getByLabelText("Chromecast IP address"), { target: { value: "192.168.1.25" } });
  fireEvent.click(screen.getByRole("button", { name: "Start casting" }));
  expect(await screen.findByRole("alert")).toHaveTextContent("Cannot convert subtitles");
});

it("offers track changes while keeping local sound settings off the TV remote", async () => {
  const snapshot = await backend.playerState();
  vi.spyOn(backend, "playerState").mockResolvedValue({ ...snapshot!, castDevice: "Bedroom", castServer: "Home" });
  const control = vi.spyOn(backend, "player").mockResolvedValue();
  renderApp("/player");
  expect(await screen.findByText("Casting to Bedroom")).toBeInTheDocument();
  expect(await screen.findByText("Video from Home")).toBeVisible();
  act(() => emit("cast-subtitles-missing", null));
  expect(await screen.findByText(/The TV did not load the subtitles/)).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "Audio track" }));
  expect(screen.queryByText("Output device")).toBeNull();
  expect(screen.queryByText("Listening mode")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Audio track" }));
  fireEvent.click(screen.getByRole("button", { name: "Play" }));
  expect(control).toHaveBeenCalledWith({ type: "toggle_pause" });
  fireEvent.click(screen.getByRole("button", { name: "Subtitles" }));
  fireEvent.click(await screen.findByText("Off"));
  expect(control).toHaveBeenCalledWith({ type: "set_subtitle_track", id: null });
  fireEvent.click(screen.getByRole("button", { name: "Stop casting" }));
  expect(control).toHaveBeenCalledWith({ type: "stop" });
});

it("distinguishes a slow source from a TV that has video ready", async () => {
  const snapshot = { ...(await backend.playerState())!, castDevice: "Bedroom", buffering: true, cacheSeconds: 0 };
  vi.spyOn(backend, "playerState").mockResolvedValue(snapshot);
  renderApp("/player");
  expect(await screen.findByText("Preparing more video…")).toBeVisible();
  act(() => emit("player://state", { ...snapshot, cacheSeconds: 14.8 }));
  expect(await screen.findByText("Waiting for the TV · 14 s ready")).toBeVisible();
  act(() => emit("player://state", { ...snapshot, buffering: false }));
  expect(screen.queryByText(/Waiting for the TV/)).toBeNull();
});

it("keeps a late receiver error visible after leaving cast controls until dismissed", async () => {
  const snapshot = await backend.playerState();
  vi.spyOn(backend, "playerState").mockResolvedValue({ ...snapshot!, castDevice: "Bedroom" });
  renderApp("/player");
  await screen.findByText("Casting to Bedroom");
  act(() => emit("cast-retrying", null));
  expect(await screen.findByText(/Reconnecting to Chromecast/)).toBeVisible();
  act(() => {
    emit("cast-failed", "Chromecast playback stalled for 30 seconds.");
    emit("player://state", snapshot);
  });
  expect(await screen.findByRole("alert")).toHaveTextContent("stalled for 30 seconds");
  expect(screen.queryByText("Casting to Bedroom")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "OK" }));
  expect(screen.queryByRole("alert")).toBeNull();
});

it("remembers a forced compatibility profile and passes it to a manual receiver", async () => {
  vi.spyOn(backend, "castDevices").mockResolvedValue([]);
  const start = vi.spyOn(backend, "castStart").mockResolvedValue();
  const view = renderApp("/player");
  fireEvent.click(await screen.findByRole("button", { name: "Cast to Chromecast" }));
  await screen.findByText(/No Chromecast found/);
  fireEvent.change(screen.getByLabelText("Cast quality"), { target: { value: "720p" } });
  view.unmount();
  renderApp("/player");
  fireEvent.click(await screen.findByRole("button", { name: "Cast to Chromecast" }));
  await screen.findByText(/No Chromecast found/);
  expect(screen.getByLabelText("Cast quality")).toHaveValue("720p");
  fireEvent.change(screen.getByLabelText("Chromecast IP address"), { target: { value: "192.168.1.25" } });
  fireEvent.click(screen.getByRole("button", { name: "Start casting" }));
  expect(start).toHaveBeenCalledWith(expect.objectContaining({address: "192.168.1.25"}), location, "720p");
  await waitForCastDialogToClose();
});

it("reports progress while preparing the TV and lets the user cancel", async () => {
  vi.spyOn(backend, "castDevices").mockResolvedValue([{ name: "Family Room", address: "192.168.10.2" }]);
  vi.spyOn(backend, "castStart").mockImplementation(() => new Promise(() => {}));
  const command = vi.spyOn(backend, "player").mockResolvedValue();
  renderApp("/player");
  fireEvent.click(await screen.findByRole("button", { name: "Cast to Chromecast" }));
  fireEvent.click(await screen.findByRole("button", { name: /Family Room/ }));
  act(() => emit("cast-progress", "video"));
  expect(screen.getByText("Preparing the first video segments…")).toBeVisible();
  act(() => emit("cast-progress", "load"));
  expect(screen.getByText("Waiting for the TV to load the video…")).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  expect(command).toHaveBeenCalledWith({ type: "stop" });
});

it("records Cast phases from the dialog without retaining the device or media address", async () => {
  const tv = { name: "Bedroom", address: "192.168.10.2" };
  vi.spyOn(backend, "castDevices").mockResolvedValue([tv]);
  vi.spyOn(backend, "castStart").mockImplementation(async () => {
    emit("cast-progress", "video");
    await new Promise((resolve) => setTimeout(resolve, 10));
    emit("cast-progress", "load");
    await new Promise((resolve) => setTimeout(resolve, 10));
  });
  setMeasuring(true);
  try {
    renderApp("/player");
    fireEvent.click(await screen.findByRole("button", { name: "Cast to Chromecast" }));
    fireEvent.click(await screen.findByRole("button", { name: /Bedroom/ }));
    await waitFor(() => expect(startupTimes().samples).toHaveLength(1));
    const [sample] = startupTimes().samples;
    expect(sample?.stages?.video).toBeGreaterThan(0);
    expect(sample?.stages?.load).toBeGreaterThan(0);
    expect(JSON.stringify(sample)).not.toMatch(/Bedroom|192\.168|secret/);
  } finally {
    setMeasuring(false);
  }
});

it("shows the chosen audio and prevents Original quality silently dropping its timing", async () => {
  localStorage.setItem("kinora.cast.quality", "original");
  const snapshot = await backend.playerState();
  vi.spyOn(backend, "playerState").mockResolvedValue({ ...snapshot!, audioDelay: -0.25 });
  const tv = { name: "Living room", address: "192.168.10.2" };
  vi.spyOn(backend, "castDevices").mockResolvedValue([tv]);
  const start = vi.spyOn(backend, "castStart").mockResolvedValue();
  renderApp("/player");
  fireEvent.click(await screen.findByRole("button", { name: "Cast to Chromecast" }));
  expect(await screen.findByText(/Audio on TV · English.*-250 ms/)).toBeVisible();
  fireEvent.click(await screen.findByRole("button", { name: /Living room/ }));
  expect(await screen.findByRole("alert")).toHaveTextContent("Choose Automatic");
  expect(start).not.toHaveBeenCalled();
  fireEvent.change(screen.getByLabelText("Cast quality"), { target: { value: "auto" } });
  fireEvent.click(screen.getByRole("button", { name: /Living room/ }));
  await waitFor(() => expect(start).toHaveBeenCalledWith(tv, location, "auto"));
  await waitForCastDialogToClose();
});

it.each(["rd", "torrent"] as const)("only hands %s to the explicitly selected login in Automatic", async kind => {
  const tv = { name: "Den", address: "192.168.10.2" };
  const identity = { id: 8, username: "Ada", url: "https://nas:8686", createdAt: 123 };
  vi.spyOn(backend, "castDevices").mockResolvedValue([tv]);
  vi.spyOn(backend, "castStreamKind").mockResolvedValue(kind);
  vi.spyOn(backend, "remoteServers").mockResolvedValue([{ ...identity, name: "Home", streamMaxHeight: null }]);
  const start = vi.spyOn(backend, "castStart").mockResolvedValue();
  renderApp("/player");
  fireEvent.click(await screen.findByRole("button", { name: "Cast to Chromecast" }));
  const select = await screen.findByLabelText("Play from");
  expect(select).toHaveValue("");
  fireEvent.change(select, { target: { value: "8" } });
  expect(screen.getByText(kind === "rd" ? /temporary RD/ : /public torrent/)).toBeInTheDocument();
  expect(start).not.toHaveBeenCalled();
  fireEvent.click(await screen.findByRole("button", { name: /Den/ }));
  expect(start).toHaveBeenCalledWith({ ...tv, streamServer: { ...identity, kind } }, location, "auto");
  await waitForCastDialogToClose();
});

it.each(["hdmv_pgs_subtitle", "dvd_subtitle", "dvbsub"])("only renders %s with an explicitly chosen server", async codec => {
  const tv = { name: "Den", address: "192.168.10.2" };
  const identity = { id: 8, username: "Ada", url: "https://nas:8686", createdAt: 123 };
  const snapshot = (await backend.playerState())!;
  const tracks = snapshot.tracks.map(track => track.kind === "subtitle" ? { ...track, codec, external: false } : track);
  vi.spyOn(backend, "playerState").mockResolvedValue({ ...snapshot, tracks });
  vi.spyOn(backend, "castDevices").mockResolvedValue([tv]);
  vi.spyOn(backend, "castStreamKind").mockResolvedValue("torrent");
  vi.spyOn(backend, "remoteServers").mockResolvedValue([{ ...identity, name: "Home", streamMaxHeight: null }]);
  const start = vi.spyOn(backend, "castStart").mockResolvedValue();
  renderApp("/player");
  fireEvent.click(await screen.findByRole("button", { name: "Cast to Chromecast" }));
  const select = await screen.findByLabelText("Play from");
  fireEvent.click(await screen.findByRole("button", { name: /Den/ }));
  expect(screen.getByRole("alert")).toHaveTextContent(/picture subtitles/);
  expect(start).not.toHaveBeenCalled();
  fireEvent.change(select, { target: { value: "8" } });
  expect(screen.getByText(/burn this subtitle into the picture/)).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: /Den/ }));
  await waitFor(() => expect(start).toHaveBeenCalledWith({ ...tv, streamServer: { ...identity, kind: "torrent" } }, location, "auto"));
  await waitForCastDialogToClose();
});

it("asks again for RD+ actions after changing the selected server", async () => {
  const tv = { name: "Den", address: "192.168.10.2" };
  const id = { id: 8, username: "Ada", url: "https://nas:8686", createdAt: 123 };
  const episode = "kinora-stream://v1/org.kinora.open-streams/series/tt1234567/1/1";
  await mockCall("player_open", {location:episode,resume:false});
  vi.spyOn(backend, "castDevices").mockResolvedValue([tv]);
  vi.spyOn(backend, "castStreamKind").mockResolvedValue("rd");
  vi.spyOn(backend, "remoteServers").mockResolvedValue([{ ...id, name: "Home", streamMaxHeight: null }]);
  const start = vi.spyOn(backend, "castStart").mockResolvedValue();
  renderApp("/player");
  fireEvent.click(await screen.findByRole("button", { name: "Cast to Chromecast" }));
  const from = await screen.findByLabelText("Play from");
  const select = (value:string) => fireEvent.change(from, {target:{value}});
  select("8");
  const renew = () => screen.getByRole("switch",{name:"Renew expired RD+ links"});
  const next = () => screen.getByRole("switch",{name:"Play matching episodes from my RD+ cloud"});
  expect(renew()).toHaveAttribute("aria-checked","false");
  fireEvent.click(renew());
  expect(next()).toHaveAttribute("aria-checked","false");
  select("");
  select("8");
  expect(renew()).toHaveAttribute("aria-checked","false");
  fireEvent.click(next());
  fireEvent.click(await screen.findByRole("button", { name: /Den/ }));
  expect(start).toHaveBeenCalledWith({ ...tv, streamServer: { ...id, kind:"rd",autoNext:true } }, episode, "auto");
  await waitForCastDialogToClose();
});

it("shows the native plan, learns only the working TV profile and resets it", async () => {
  const tv = {name: "Family", address: "192.168.0.8"};
  const id = "0123456789abcdef0123456789abcdef";
  const moved = { ...tv, address: "192.168.0.9" };
  vi.spyOn(backend, "castDevices")
    .mockResolvedValueOnce([{ ...tv, id }])
    .mockResolvedValue([{ ...moved, id }, {name: "Den", address: tv.address}]);
  const start = vi.spyOn(backend, "castStart").mockImplementation(async ({ address }) => {
    emit("cast-route", [address, "encode", "720p"]);
  });
  const preview = vi.spyOn(backend, "castPreview").mockResolvedValue("remux");
  renderApp("/player");
  const open = await screen.findByRole("button", { name: "Cast to Chromecast" });
  fireEvent.click(open);
  expect(await screen.findByText(/Planned playback.*repackages/)).toBeVisible();
  expect(start).not.toHaveBeenCalled();
  fireEvent.click(await screen.findByRole("button", {name: /Family/}));
  await waitForCastDialogToClose();
  fireEvent.click(open);
  expect(await screen.findByRole("button", {name: /Family.*720p/})).toBeVisible();
  expect(screen.getByRole("button", {name: /Den/})).not.toHaveTextContent("720p");
  const picker = screen.getByLabelText("Cast quality");
  expect(picker).toHaveValue("saved");
  fireEvent.change(picker, {target: {value: "auto"}});
  expect(screen.queryByText(/Saved quality/)).toBeNull();
  fireEvent.change(picker, {target: {value: "saved"}});
  expect(screen.getByRole("button", {name: /Family.*720p/})).toBeVisible();
  fireEvent.click(screen.getByRole("button", {name: /Family/}));
  await waitForCastDialogToClose();
  expect(preview).toHaveBeenCalledWith(location, "720p", undefined);
  expect(start).toHaveBeenLastCalledWith(moved, location, "720p");
  expect(JSON.parse(localStorage.getItem("kinora.cast.receivers")!)).toEqual([{receiver: id, quality: "720p"}]);
  fireEvent.click(open);
  fireEvent.click(await screen.findByRole("button", {name: "Reset saved TV choices"}));
  expect(screen.queryByText(/Saved quality/)).toBeNull();
  expect(localStorage.getItem("kinora.cast.receivers")).toBeNull();
});

it("blocks a failed encoder check before pausing the phone", async () => {
  vi.spyOn(backend, "castPreview").mockRejectedValue(new Error("H.264 encoding unavailable"));
  vi.spyOn(backend, "castDevices").mockResolvedValue([{name: "Family", address: "192.168.0.8"}]);
  const start = vi.spyOn(backend, "castStart");
  const player = vi.spyOn(backend, "player");
  renderApp("/player");
  fireEvent.click(await screen.findByRole("button", { name: "Cast to Chromecast" }));
  await screen.findByText("H.264 encoding unavailable");
  fireEvent.click(await screen.findByRole("button", {name: /Family/}));
  expect(start).not.toHaveBeenCalled();
  expect(player).not.toHaveBeenCalled();
});

it("requires confirmation before local playback and keeps a remote reconnect distinct", async () => {
  const local = (await backend.playerState())!;
  const player = vi.spyOn(backend, "player").mockResolvedValue();
  const quality = vi.spyOn(backend, "castQuality").mockResolvedValue();
  renderApp("/player");
  await screen.findByRole("button", {name: "Cast to Chromecast"});
  act(() => {
    emit("cast-route", ["192.168.0.8", "direct", "auto"]);
    emit("player://state", { ...local, castDevice: "Family", paused: false, buffering: false });
    emit("cast-retrying", true);
  });
  expect(await screen.findByText(/Reconnecting the remote/)).toBeVisible();
  fireEvent.change(screen.getByRole("combobox", { name: "Cast quality" }), {target:{value:"720p"}});
  await waitFor(() => expect(quality).toHaveBeenCalledWith(location, "720p"));
  act(() => {
    emit("player://state", { ...local, paused: true, position: 720 });
    emit("cast-failed", "Chromecast stopped responding");
  });
  const resume = await screen.findByRole("button", {name: "Continue on this device"});
  expect(resume).toBeDisabled();
  expect(player).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("switch", {name: /TV has stopped/}));
  fireEvent.click(resume);
  await waitFor(() => expect(player).toHaveBeenCalledWith({type: "play"}));
});
