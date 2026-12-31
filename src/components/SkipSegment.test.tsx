import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router";
import { afterEach, expect, it, vi } from "vitest";
import { PlayerPage } from "@/pages/Player";
import { backend, PLAYER_ENDED_EVENT, PLAYER_STATE_EVENT } from "@/services/backend";
import { defaultSettings, emit } from "@/services/mock";
import { requestMarkers } from "@/services/autoIntro";
import { skipTarget } from "@/services/segments";
import { usePlayer } from "@/stores/player";
import { useSettings } from "@/stores/settings";
import { resetStores, seed } from "@/test/app";
import { items } from "@/services/mockLibrary";
import { WatchScreen } from "./WatchScreen";
import { SkipSegment } from "./SkipSegment";

let disconnect: (() => void) | undefined;
afterEach(() => {
  disconnect?.();
  disconnect = undefined;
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

async function automatic(castDevice?: string) {
  const settings = defaultSettings();
  settings.playback.auto_skip_intro = true;
  useSettings.setState({ settings });
  await backend.playStream(location, "https://example.test/episode.mp4", "A Series", undefined, undefined, true);
  disconnect = await usePlayer.getState().connect();
  const s = { ...usePlayer.getState().snapshot!, castDevice, hasVideo: !castDevice, paused: false, idle: false, buffering: false,
    duration: 2700, position: 100, chapters: [] };
  const send = vi.spyOn(backend, "player").mockResolvedValue(undefined);
  return { s, send, settings };
}

it.each([undefined, "Living Room"])("only auto-skips a confirmed intro once per playback, also on Cast (%s)", async cast => {
  const { s, send } = await automatic(cast);
  const lookup = vi.spyOn(backend, "streamSegments").mockResolvedValue(markers);
  emit(PLAYER_STATE_EVENT, { ...s, paused: true });
  emit(PLAYER_STATE_EVENT, { ...s, checkingResume: true });
  emit(PLAYER_STATE_EVENT, { ...s, buffering: true });
  expect(lookup).not.toHaveBeenCalled();
  emit(PLAYER_STATE_EVENT, s);
  await requestMarkers(location);
  expect(lookup).toHaveBeenCalledTimes(1);
  expect(send).not.toHaveBeenCalled();
  emit(PLAYER_STATE_EVENT, { ...s, position: 101 });
  expect(send).toHaveBeenCalledWith({ type: "seek_to", seconds: 146.5 });
  for (const position of [102, 150, 100, 2660]) emit(PLAYER_STATE_EVENT, { ...s, position });
  expect(send).toHaveBeenCalledTimes(1);
  emit(PLAYER_ENDED_EVENT, { reason: "stop", location });
  emit(PLAYER_STATE_EVENT, { ...s, position: 30, chapters: [{ title: "Opening", time: 12 }, { title: "One", time: 90 }] });
  expect(send).toHaveBeenCalledTimes(2);
  expect(send).toHaveBeenLastCalledWith({ type: "seek_to", seconds: 90 });
});

it("leaves estimates, intentional rewinds, disabled auto-skip and credits to the viewer", async () => {
  expect(defaultSettings().playback.auto_skip_intro).toBe(false);
  const { s, send, settings } = await automatic();
  const lookup = vi.spyOn(backend, "streamSegments");
  settings.metadata.online_lookup = false;
  emit(PLAYER_STATE_EVENT, { ...s, position: 20 });
  const chapters = [{ title: "Intro", time: 40 }, { title: "Story", time: 90 }, { title: "Credits", time: 2630 }];
  emit(PLAYER_STATE_EVENT, { ...s, chapters, position: 99 });
  emit(PLAYER_STATE_EVENT, { ...s, chapters, position: 60 });
  emit(PLAYER_STATE_EVENT, { ...s, chapters, position: 2640 });
  emit(PLAYER_ENDED_EVENT, { reason: "stop", location });
  settings.playback.auto_skip_intro = false;
  emit(PLAYER_STATE_EVENT, { ...s, chapters, position: 60 });
  expect(send).not.toHaveBeenCalled();
  expect(lookup).not.toHaveBeenCalled();
});

it("does not seek in a different video when a marker lookup is delayed", async () => {
  const { s, send } = await automatic();
  let deliver!: (value: typeof markers) => void;
  vi.spyOn(backend, "streamSegments").mockReturnValue(new Promise(resolve => { deliver = resolve; }));
  emit(PLAYER_STATE_EVENT, s);
  const request = requestMarkers(location);
  const other = { ...s, location: "/next.mkv" };
  emit(PLAYER_STATE_EVENT, other);
  deliver(markers);
  await request;
  emit(PLAYER_STATE_EVENT, other);
  expect(send).not.toHaveBeenCalled();
});

it("previews the next episode and lets the viewer cancel, using the show poster when spoilers are hidden", async () => {
  const { s, settings } = await automatic();
  const next = { season: 1, episode: 3, title: "Third", thumbnail: "https://example.test/secret.jpg", id: "3" };
  const poster = "https://example.test/poster.jpg";
  const meta = { type: "series", name: "A Series", id: "tt0903747", poster,
    videos: [{ season: 1, episode: 2, id: "2", title: "Second" }, next] };
  settings.playback.autoplay_stream_episodes = true;
  vi.spyOn(backend, "streamSegments").mockResolvedValue(null);
  usePlayer.setState({ episode: { location, torrent: false, filename: "second.mp4", kind: "direct", quality: "720p", year: 2026, meta } });
  const snapshot = { ...s, position: 2692 };
  const { container, rerender } = render(<SkipSegment s={snapshot} />);
  expect(screen.getByText(/S01E03 · Third/)).toBeVisible();
  expect(container.querySelector("img")).toHaveAttribute("src", next.thumbnail);
  act(() => useSettings.setState({ settings: { ...settings, interface: { ...settings.interface, hide_spoilers: true } } }));
  rerender(<SkipSegment s={{ ...snapshot, position: 2696 }} />);
  expect(container.querySelector("img")).toHaveAttribute("src", poster);
  await userEvent.click(screen.getByRole("button", { name: /Autoplay in 4 s · Cancel/ }));
  expect(usePlayer.getState().episode).toBeNull();
  expect(container.querySelector("[data-cancel-autoplay]")).toBeNull();
});

it("cancels the queued episode without interrupting the current video or discarding Next", async () => {
  await seed("tv");
  const pair = items.filter(item => item.kind === "episode" && !item.watched).slice(0, 2);
  pair[1]!.poster = "https://example.test/next.jpg";
  await backend.playItems(pair.map(item => item.id));
  await backend.player({ type: "pause" });
  const queue = await backend.queueState();
  const s = { ...(await backend.playerState())!, duration: 2700, position: 2692, paused: false, idle: false, buffering: false };
  usePlayer.setState({ queue, snapshot: s });
  useSettings.setState({ settings: defaultSettings() });
  const control = vi.spyOn(backend, "player");
  const { container } = render(<SkipSegment s={s} />);
  expect(await screen.findByText(/Next up · S01E04/)).toBeVisible();
  expect(container.querySelector("img")).toHaveAttribute("src", pair[1]!.poster);
  await userEvent.click(screen.getByRole("button", { name: /Autoplay in 8 s · Cancel/ }));
  expect(container.querySelector("[data-cancel-autoplay]")).toBeNull();
  expect(control).not.toHaveBeenCalled();
  expect(await backend.queueState()).toMatchObject({ current: 0, hasNext: true, stopAfterCurrent: true });
  expect(await backend.queue({ type: "next" })).toMatchObject({ current: 1, stopAfterCurrent: false });
});
