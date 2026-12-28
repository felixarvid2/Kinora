import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router";
import { afterEach, expect, it, vi } from "vitest";
import { PlayerPage } from "@/pages/Player";
import { backend } from "@/services/backend";
import { defaultSettings } from "@/services/mock";
import { skipTarget } from "@/services/segments";
import { usePlayer } from "@/stores/player";
import { useSettings } from "@/stores/settings";
import { resetStores } from "@/test/app";
import { WatchScreen } from "./WatchScreen";

afterEach(() => {
  vi.restoreAllMocks();
  resetStores();
});

const location = "kinora-stream://v1/demo/series/tt0903747/1/2";
const markers = {
  intro: { start_ms: 82000, end_ms: 146500 },
  outro: { start_ms: 2650000, end_ms: 2700000 },
  post_credits: { start_ms: 2690000, end_ms: 2700000 },
};

it.each([true, false])("uses episode markers to seek in the player (casting %s)", async (casting) => {
  const segments = vi.spyOn(backend, "streamSegments").mockResolvedValue(markers);
  useSettings.setState({ settings: defaultSettings() });
  await backend.playStream(location, "https://example.test/episode.mp4", "A Series");
  const s = { ...(await backend.playerState())!, position: 100, duration: 2700, chapters: [],
    castDevice: casting ? "Living Room" : undefined };
  usePlayer.setState({ snapshot: s });
  const command = vi.spyOn(backend, "player");
  render(<MemoryRouter>{casting ? <PlayerPage /> : <WatchScreen s={s} title="A Series">{null}</WatchScreen>}</MemoryRouter>);
  if (casting) await screen.findByText("Casting to Living Room");
  await userEvent.click(await screen.findByRole("button", { name: "Skip intro" }));
  expect(segments).toHaveBeenCalledWith("tt0903747", [1, 2]);
  expect(command).toHaveBeenCalledWith({ type: "seek_to", seconds: 146.5 });
  if (casting) {
    act(() => usePlayer.setState({ snapshot: { ...s, position: 2670 } }));
    await userEvent.click(await screen.findByRole("button", { name: "Skip credits" }));
    expect(command).toHaveBeenLastCalledWith({ type: "seek_to", seconds: 2690 });
    expect(segments).toHaveBeenCalledTimes(1);
  }
});

it("uses chapters without contacting IntroDB when metadata lookups are off", async () => {
  const segments = vi.spyOn(backend, "streamSegments");
  const settings = defaultSettings();
  settings.metadata.online_lookup = false;
  useSettings.setState({ settings });
  await backend.playStream(location, "https://example.test/episode.mp4", "A Series");
  const s = { ...(await backend.playerState())!, position: 8, duration: 2700,
    chapters: [{ time: 0, title: "Intro" }, { time: 65, title: "Act 1" }] };
  render(<MemoryRouter><WatchScreen s={s} title="A Series">{null}</WatchScreen></MemoryRouter>);
  expect(await screen.findByRole("button", { name: "Skip intro" })).toBeVisible();
  expect(segments).not.toHaveBeenCalled();
});

it("respects the file's actual chapter boundaries and preserves post-credit scenes", () => {
  const s = { duration: 2700, position: 100, chapters: [
    { time: 70, title: "Opening Credits" }, { time: 123, title: "Act 1" },
    { time: 2650, title: "Eftertexter" }, { time: 2695, title: "Epilogue" },
  ] };
  expect(skipTarget(s, markers, true)?.seconds).toBe(123);
  expect(skipTarget({ ...s, position: 2660 }, markers, true)?.seconds).toBe(2690);
  expect(skipTarget({ ...s, position: 2692 }, markers, true)).toBeNull();
  expect(skipTarget({ ...s, position: 2660 }, null, true)?.seconds).toBe(2695);
  expect(skipTarget({ ...s, position: 2696 }, null, true)).toBeNull();
});

it("only offers estimated distances without markers and rejects times from other cuts", () => {
  const s = { position: 20, duration: 1800, chapters: [] };
  expect(skipTarget(s, null, true)).toEqual({ kind: "intro", seconds: 110, estimate: true });
  expect(skipTarget(s, null, false)).toBeNull();
  expect(skipTarget(s, markers, true)).toBeNull();
  expect(skipTarget(s, { ...markers, intro: null, no_intro: true }, true)).toBeNull();
  expect(skipTarget({ ...s, position: 1750 }, null, true)).toEqual({ kind: "credits", seconds: 1798, estimate: true });
  expect(skipTarget({ ...s, position: 1750 }, markers, true)).toBeNull();
});

it("offers a source change after three seconds of buffering at 29 minutes, even with hidden controls", async () => {
  useSettings.setState({ settings: defaultSettings() });
  await backend.playStream(location, "https://example.test/episode.mp4", "A Series");
  const s = { ...(await backend.playerState())!, position: 1740, duration: 2700, paused: false, buffering: true };
  const view = (buffering: boolean) => <MemoryRouter><WatchScreen s={{ ...s, buffering }} title="A Series"
    stallAction={<button>Choose another source</button>}>{null}</WatchScreen></MemoryRouter>;
  vi.useFakeTimers();
  try {
    const { rerender } = render(view(true));
    act(() => vi.advanceTimersByTime(2999));
    expect(screen.queryByText("Choose another source")).toBeNull();
    rerender(view(true));
    act(() => vi.advanceTimersByTime(1001));
    expect(screen.getByText("Choose another source")).toBeVisible();
    rerender(view(false));
    expect(screen.queryByText("Choose another source")).toBeNull();
  } finally { vi.useRealTimers(); }
});
