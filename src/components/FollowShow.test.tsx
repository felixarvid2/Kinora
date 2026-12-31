import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, useLocation } from "react-router";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { localDay } from "@/services/episodeDates";
import { checkAirDates, getShow, readFollows, saveShow, setAlerts, useFollows } from "@/services/followedShows";
import { streamShow } from "@/services/seriesCalendar";
import { backend } from "@/services/backend";
import { items } from "@/services/mockLibrary";
import { defaultSettings } from "@/services/mock";
import { renderApp, resetStores, seed, settleRoute } from "@/test/app";
import { useSettings } from "@/stores/settings";
import { CalendarButton, FollowShow } from "./FollowShow";

const location = "kinora-stream://v1/demo/series/tt1234567";
const show = streamShow({ title: "Test show", location, year: 2026, poster: null });
const start = new Date();
const first = { title: "First", season: 1, episode: 1, released: localDay(start) };
const nextMonth = new Date(start.getFullYear(), start.getMonth() + 1, 4);
const second = { title: "Second", season: 1, episode: 2, released: localDay(nextMonth) };

beforeEach(() => {
  resetStores();
  localStorage.clear();
  useFollows.setState({ shows: [], pending: [], failed: [] });
});
afterEach(() => {
  vi.restoreAllMocks();
  localStorage.clear();
  resetStores();
});

function Current() {
  const page = useLocation();
  return <output>{page.pathname} {JSON.stringify(page.state)}</output>;
}

it("browses premieres by month offline and opens the requested episode", async () => {
  const user = userEvent.setup();
  vi.spyOn(navigator, "onLine", "get").mockReturnValue(false);
  render(<MemoryRouter><FollowShow info={show} episodes={[first, second]} /><CalendarButton /><Current /></MemoryRouter>);
  await user.click(screen.getByRole("button", { name: "Follow show" }));
  await user.click(screen.getByRole("button", { name: "Notify me about new episodes of Test show" }));
  await user.click(screen.getByRole("button", { name: "Episode calendar" }));
  const dialog = within(await screen.findByRole("dialog"));
  expect(await dialog.findByText("Offline · Showing saved dates")).toBeVisible();
  expect(dialog.getByRole("button", { name: "Refresh shows" })).toBeDisabled();
  expect(dialog.getByText("1 episode left")).toBeVisible();
  expect(dialog.getByRole("button", { name: /S01E01/ })).toHaveTextContent("First");
  await user.click(dialog.getByRole("button", { name: "Next month" }));
  expect(dialog.queryByText(/S01E01/)).toBeNull();
  expect(dialog.getByRole("button", { name: /S01E02/ })).toHaveTextContent("Upcoming");
  await user.click(dialog.getByRole("button", { name: "This month" }));
  await user.click(dialog.getByRole("button", { name: /S01E01/ }));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByRole("status")).toHaveTextContent("/streams");
  expect(screen.getByRole("status")).toHaveTextContent('"episode":{"season":1,"episode":1}');
});

it("shows an unread badge, clears it without marking the episode watched and removes unfollowed shows", async () => {
  const user = userEvent.setup();
  saveShow(show, [first], "follow", new Date(start.getFullYear(), start.getMonth(), start.getDate() - 2));
  setAlerts(location, true);
  render(<MemoryRouter><CalendarButton compact /></MemoryRouter>);
  act(() => checkAirDates(start));
  expect(screen.getByLabelText("1 new episode available")).toHaveTextContent("1");
  await user.click(screen.getByRole("button", { name: "Episode calendar" }));
  const dialog = within(await screen.findByRole("dialog"));
  await user.click(await dialog.findByRole("button", { name: "Mark alerts as read" }));
  expect(screen.queryByLabelText("1 new episode available")).toBeNull();
  expect(getShow(location)?.episodes[0]?.watched).toBeFalsy();
  await user.click(dialog.getByRole("button", { name: "Stop following Test show" }));
  expect(readFollows()).toHaveLength(0);
  expect(dialog.getByText(/Follow a show in/)).toBeVisible();
});

it("follows a local series from its detail and plays the first unfinished episode from Home offline", async () => {
  vi.spyOn(navigator, "onLine", "get").mockReturnValue(false);
  await seed("tv");
  const series = items.find(row => row.title === "Northern Lights")!;
  const third = items.find(row => row.parentTitle === series.title && row.seasonNumber === 1 && row.episodeNumber === 3)!;
  const play = vi.spyOn(backend, "playItem");
  const view = renderApp("/item/" + series.id);
  fireEvent.click(await screen.findByRole("button", { name: "Follow show" }));
  await screen.findByRole("button", { name: "Following" });
  expect(readFollows()[0]?.episodes).toHaveLength(12);
  view.unmount();
  renderApp("/");
  const section = (await screen.findByRole("heading", { name: "New from followed shows" })).closest("section")!;
  expect(section).toHaveTextContent("Episode 3");
  fireEvent.click(within(section).getByRole("button", { name: /Play/ }));
  await waitFor(() => expect(play).toHaveBeenCalledWith(third.id, true));
});

it("keeps the calendar accessible without a local TV library and when Home rows are hidden", async () => {
  const settings = defaultSettings();
  settings.interface.home_sections = [];
  vi.spyOn(backend, "getSettings").mockResolvedValue(settings);
  const view = renderApp("/tv");
  await settleRoute();
  expect(await screen.findByRole("button", { name: "Episode calendar" })).toBeVisible();
  view.unmount();
  useSettings.setState({ settings });
  renderApp("/");
  fireEvent.click(await screen.findByRole("button", { name: "Episode calendar" }));
  expect(await screen.findByRole("dialog", { name: "Episode calendar" })).toBeVisible();
  expect(screen.queryByRole("region", { name: "Featured" })).toBeNull();
});
