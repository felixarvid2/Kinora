import { act, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { backend } from "@/services/backend";
import { TorrentWait } from "./TorrentWait";

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

it("shows only verified pieces for the active scene and no ETA without speed", async () => {
  vi.useFakeTimers();
  const status = vi.spyOn(backend, "torrentReadiness")
    .mockResolvedValueOnce({ready: 31, total: 32, seconds: null})
    .mockResolvedValueOnce({ready: 31, total: 32, seconds: 4})
    .mockResolvedValueOnce({ready: 32, total: 32, seconds: 0});
  const started = vi.spyOn(backend, "streamPluginTorrent");
  const {unmount} = render(<TorrentWait location="episode" />);
  await act(async () => {});
  expect(screen.getByRole("status")).toHaveTextContent("31 of 32 ready · Waiting for data");
  await act(() => vi.advanceTimersByTimeAsync(1200));
  expect(screen.getByRole("status")).toHaveTextContent("About 4 s left");
  await act(() => vi.advanceTimersByTimeAsync(1200));
  expect(screen.getByRole("status")).toHaveTextContent("Torrent pieces near this scene are ready");
  unmount();
  await act(() => vi.advanceTimersByTimeAsync(2500));
  expect(status).toHaveBeenCalledTimes(3);
  expect(started).not.toHaveBeenCalled();
});

it("ignores late piece counts after switching titles and never polls a direct stream", async () => {
  vi.useFakeTimers();
  type Counts = { ready: number; total: number; seconds: number };
  let release!: (counts: Counts) => void;
  const old = new Promise<Counts>(resolve => { release = resolve; });
  const status = vi.spyOn(backend, "torrentReadiness").mockReturnValueOnce(old).mockResolvedValue(null);
  const {rerender} = render(<TorrentWait location="old" />);
  rerender(<TorrentWait location="new" />);
  await act(async () => release({ready: 0, total: 32, seconds: 10}));
  await act(() => vi.advanceTimersByTimeAsync(2500));
  expect(screen.queryByRole("status")).toBeNull();
  expect(status).toHaveBeenCalledTimes(2);
});
