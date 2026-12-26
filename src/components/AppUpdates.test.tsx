import { fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { renderApp, resetStores } from "@/test/app";
import { backend } from "@/services/backend";
import { useUpdates } from "./AppUpdates";

beforeEach(() => {
  resetStores();
  useUpdates.setState(useUpdates.getInitialState(), true);
});

afterEach(() => {
  localStorage.removeItem("kinora.autoUpdates");
  delete window.__KINORA_DEB__;
  vi.restoreAllMocks();
});

function android() {
  vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Android 14");
  return vi.spyOn(backend, "appUpdate");
}

it("checks Android at startup but asks before installing and again after granting access", async () => {
  const request = android().mockResolvedValueOnce({ status: "ready", version: "0.11.0" })
    .mockResolvedValueOnce({ status: "permission" }).mockResolvedValueOnce({ status: "opened" });
  renderApp("/");
  const install = await screen.findByRole("button", { name: "Install" });
  expect(request).toHaveBeenCalledExactlyOnceWith("auto", undefined);
  fireEvent.click(install);
  await screen.findByText(/Allow Kinora to install apps/);
  expect(request).toHaveBeenLastCalledWith("install", "0.11.0");
  fireEvent(document, new Event("visibilitychange"));
  expect(request).toHaveBeenCalledTimes(2);
  fireEvent.click(install);
  await waitFor(() => expect(screen.queryByText(/ready to install/)).toBeNull());
  expect(request).toHaveBeenCalledTimes(3);
});

it("keeps a dismissed download accessible in Settings and respects opting out", async () => {
  const request = android().mockResolvedValue({ status: "ready", version: "1.0.0" });
  const home = renderApp("/");
  fireEvent.click(await screen.findByRole("button", { name: "Remind me later" }));
  expect(screen.queryByText(/ready to install/)).toBeNull();
  home.unmount();
  renderApp("/settings/about");
  await screen.findByText("Kinora 1.0.0 is ready to install");
  fireEvent.click(screen.getByRole("switch", { name: "Download app updates automatically" }));
  expect(localStorage.getItem("kinora.autoUpdates")).toBe("off");
  request.mockClear();
  fireEvent(window, new Event("online"));
  expect(request).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Check for updates" }));
  await waitFor(() => expect(request).toHaveBeenCalledExactlyOnceWith("check", undefined));
});

it("recovers from a failed check without suggesting installation", async () => {
  const request = android().mockRejectedValueOnce(new Error("offline")).mockResolvedValueOnce({ status: "current" });
  renderApp("/settings/about");
  await screen.findByText(/Update failed/);
  expect(screen.queryByRole("button", { name: "Install" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Check for updates" }));
  await screen.findByText("Kinora is up to date.");
  expect(request).toHaveBeenCalledTimes(2);
});

it("does not request packages on unsupported desktops or in a browser", async () => {
  const request = vi.spyOn(backend, "appUpdate");
  renderApp("/settings/about");
  await screen.findByText(/A local-first media center/);
  expect(request).not.toHaveBeenCalled();
  expect(screen.queryByRole("button", { name: "Check for updates" })).toBeNull();
});

it("reports an installation failure and lets the user check again", async () => {
  android().mockResolvedValueOnce({ status: "ready", version: "0.11.0" })
    .mockRejectedValueOnce(new Error("cache cleared"))
    .mockResolvedValueOnce({ status: "ready", version: "0.11.0" });
  renderApp("/settings/about");
  fireEvent.click(await screen.findByRole("button", { name: "Install" }));
  await screen.findByText(/Could not start installation/);
  fireEvent.click(screen.getByRole("button", { name: "Check for updates" }));
  await screen.findByText("Kinora 0.11.0 is ready to install");
});

it("checks for Linux releases at startup and only opens the package on request", async () => {
  window.__KINORA_DEB__ = true;
  const path = "/home/test/.local/share/kinora/cache/updates/Kinora_amd64.deb";
  const request = vi.spyOn(backend, "appUpdate")
    .mockResolvedValueOnce({ status: "ready", version: "0.11.0", path })
    .mockResolvedValueOnce({ status: "manual", path });
  renderApp("/");
  const button = await screen.findByRole("button", { name: "Install" });
  expect(request).toHaveBeenCalledExactlyOnceWith("auto", undefined);
  expect(screen.getByText(/Checksum verified/)).toBeVisible();
  expect(screen.queryByText(/Android will ask/)).toBeNull();
  fireEvent.click(button);
  await screen.findByText(/Open the downloaded .deb/);
  expect(screen.getByText(path)).toBeVisible();
  expect(request).toHaveBeenLastCalledWith("install", "0.11.0");
});

it("allows manual Linux checks with automatic updates turned off", async () => {
  window.__KINORA_DEB__ = true;
  useUpdates.setState({ automatic: false });
  const request = vi.spyOn(backend, "appUpdate")
    .mockResolvedValueOnce({ status: "ready", version: "0.11.0", path: "/tmp/Kinora_amd64.deb" })
    .mockResolvedValueOnce({ status: "opened" });
  renderApp("/settings/about");
  const check = await screen.findByRole("button", { name: "Check for updates" });
  expect(request).not.toHaveBeenCalled();
  fireEvent.click(check);
  const install = await screen.findByRole("button", { name: "Install" });
  expect(request).toHaveBeenCalledExactlyOnceWith("check", undefined);
  expect(screen.getByText("/tmp/Kinora_amd64.deb")).toBeVisible();
  fireEvent.click(install);
  await waitFor(() => expect(request).toHaveBeenLastCalledWith("install", "0.11.0"));
});
