import { fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { backend } from "@/services/backend";
import { renderApp, resetStores } from "@/test/app";
import type { Download } from "@/types/api";

afterEach(() => {
  vi.restoreAllMocks();
  resetStores();
});

it("persists hidden history without deleting viewing records", async () => {
  resetStores();
  const settings = renderApp("/settings/interface");
  const history = await screen.findByRole("switch", { name: "Recently played" });
  expect(history).toBeChecked();
  fireEvent.click(history);
  await waitFor(() => expect(history).not.toBeChecked());
  settings.unmount();
  resetStores();
  const home = renderApp("/");
  await screen.findByText("Nothing in progress");
  expect(screen.queryByText("Recently played")).toBeNull();
  home.unmount();
  const restore = renderApp("/settings/interface");
  const toggle = await screen.findByRole("switch", { name: "Recently played" });
  expect(toggle).not.toBeChecked();
  fireEvent.click(toggle);
  await waitFor(() => expect(toggle).toBeChecked());
  restore.unmount();
});

it("filters unfinished downloads without removing or cancelling them", async () => {
  const remove = vi.spyOn(backend, "removeDownload");
  const pause = vi.spyOn(backend, "pauseDownload");
  vi.spyOn(backend, "downloads").mockResolvedValue([
    { id: 1, title: "Complete", kind: "movie", status: "done", sizeBytes: 100, receivedBytes: 100 },
    { id: 2, title: "Pending", kind: "movie", status: "downloading", sizeBytes: 100, receivedBytes: 50 },
  ] as Download[]);
  renderApp("/downloads");
  await screen.findAllByText("Pending");
  const filter = screen.getByRole("button", { name: "Available offline" });
  fireEvent.click(filter);
  expect(screen.queryByText("Pending")).toBeNull();
  expect(screen.getAllByText("Complete")[0]).toBeVisible();
  fireEvent.click(filter);
  expect(screen.getAllByText("Pending")[0]).toBeVisible();
  expect(remove).not.toHaveBeenCalled();
  expect(pause).not.toHaveBeenCalled();
});
