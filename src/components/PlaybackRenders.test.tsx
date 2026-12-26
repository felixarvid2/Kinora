import { Profiler } from "react";
import { MemoryRouter } from "react-router";
import { act, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { backend } from "@/services/backend";
import { resetMock } from "@/services/mock";
import { usePlayer } from "@/stores/player";
import { NowPlayingBar } from "./NowPlayingBar";
import { StreamWatch } from "./StreamWatch";

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  resetMock();
  usePlayer.setState({ snapshot: null, queue: null });
});

it("limits phone bar and episode renders to visible progress while browsing", async () => {
  vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Mozilla/5.0 (Linux; Android 14; Pixel 6)");
  vi.stubGlobal("matchMedia", () => ({ matches: true, addEventListener: () => {}, removeEventListener: () => {} }));
  const location = "kinora-stream://v1/demo/series/show/1/1";
  await backend.playStream(location, "https://example.test/episode.mp4", "Episode 1");
  await backend.player({ type: "pause" });
  const playing = { ...(await backend.playerState())!, duration: 3600, paused: false, position: 1740 };
  usePlayer.setState({ snapshot: playing });
  const bar = vi.fn();
  const episode = vi.fn();
  render(
    <MemoryRouter initialEntries={["/streams"]}>
      <Profiler id="bar" onRender={bar}><NowPlayingBar /></Profiler>
      <Profiler id="episode" onRender={episode}><StreamWatch location={location} /></Profiler>
    </MemoryRouter>,
  );
  expect(screen.getByText("29:00 of 1:00:00")).toBeInTheDocument();
  bar.mockClear();
  episode.mockClear();
  for (let i = 1; i <= 50; i++) {
    act(() => usePlayer.setState({ snapshot: { ...playing, position: 1740 + i / 10 } }));
  }
  expect(screen.getByText("29:05 of 1:00:00")).toBeInTheDocument();
  expect(episode).toHaveBeenCalledTimes(5);
  expect(bar.mock.calls.length).toBeGreaterThan(0);
  expect(bar.mock.calls.length).toBeLessThanOrEqual(2);
  act(() => usePlayer.setState({ snapshot: { ...playing, paused: true } }));
  expect(screen.getByRole("button", { name: "Play" })).toBeVisible();
});
