import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { backend } from "@/services/backend";
import { animeID, ranges, type WatchTitle } from "@/services/watchHistory";
import { useProfileRevision } from "@/services/profileQueue";
import WatchConnection from "./WatchConnection";
import { WatchAccounts } from "./WatchAccounts";

const episode: WatchTitle = {
  key: "item/25/2", title: "Star", year: 2020, season: 2, library: true, imdb: "tt1234567",
};
const review = {
  ticket: "one-comparison", local: episode, remote: "Night star",
  changes: { import: [1,2,4], export: [5,6], protected: [3], progress: 4, complete: false, restricted: false },
};
function click(name: string) { fireEvent.click(screen.getByRole("button", { name })); }
function fill(label: string, value: string) { fireEvent.change(screen.getByLabelText(label), { target: { value } }); }

afterEach(() => vi.restoreAllMocks());

it("does not read accounts or history on the settings page", () => {
  const request = vi.spyOn(backend, "watchAccounts");
  render(<WatchAccounts />);
  expect(screen.getByRole("button", { name: "Trakt" })).toBeVisible();
  expect(screen.getByRole("button", { name: "AniList" })).toBeVisible();
  expect(request).not.toHaveBeenCalled();
});

it("consumes a single preview and imports only after confirmation", async () => {
  const before = useProfileRevision.getState().value;
  const request = vi.spyOn(backend, "watchAccounts").mockResolvedValueOnce({ anilist: "Pat", trakt: null })
    .mockResolvedValueOnce([episode]).mockResolvedValueOnce(review)
    .mockResolvedValueOnce({ count: 3 }).mockResolvedValueOnce([episode]);
  render(<WatchConnection service="anilist" />);
  const button = await screen.findByRole("button", { name: "Compare history" });
  fill("Movie or season", episode.key);
  fill("AniList anime ID or link", "https://other.invalid/anime/354");
  expect(button).toBeDisabled();
  fill("AniList anime ID or link", "https://anilist.co/anime/354/Night-star/");
  fireEvent.click(button);
  await screen.findByText("Review changes");
  expect(request).toHaveBeenLastCalledWith({ action: "preview", service: "anilist", mediaId: 354, key: episode.key });
  expect(screen.getByText("Episodes 1–2, 4")).toBeVisible();
  expect(screen.getByText(/In progress and left unchanged/)).toHaveTextContent("Episodes 3");
  expect(screen.getByText(/Sets AniList progress/)).toHaveTextContent("6");
  expect(request).toHaveBeenCalledTimes(3);
  click("Mark watched in Kinora");
  expect(screen.queryByText("Review changes")).toBeNull();
  await screen.findByText("Added 3 watched items to Kinora.");
  expect(request).toHaveBeenCalledWith({ action: "apply", direction: "import", ticket: review.ticket });
  expect(useProfileRevision.getState().value).toBe(before + 1);
});

it("never resends an uncertain update and discards a comparison when the title changes", async () => {
  const request = vi.spyOn(backend, "watchAccounts")
    .mockResolvedValueOnce({ trakt: "Lou", anilist: null })
    .mockResolvedValueOnce([episode, { ...episode, key: "no-imdb", imdb: null, title: "Private file" }])
    .mockResolvedValueOnce(review).mockResolvedValueOnce(review).mockRejectedValueOnce(new Error("watch_uncertain"));
  render(<WatchConnection service="trakt" />);
  await screen.findByText("Movie or season");
  expect(screen.queryByText(/Private file/)).toBeNull();
  fill("Movie or season", episode.key);
  click("Compare history");
  await screen.findByText("Review changes");
  fill("Filter local titles", "star");
  expect(screen.queryByText("Review changes")).toBeNull();
  fill("Movie or season", episode.key);
  click("Compare history");
  await screen.findByText("Review changes");
  click("Update Trakt");
  expect(await screen.findByRole("alert")).toHaveTextContent(/did not confirm/);
  expect(screen.queryByText("Update Trakt")).toBeNull();
  expect(request).toHaveBeenCalledTimes(5);
});

it("cancels a pending code when leaving the dialog", async () => {
  const request = vi.spyOn(backend, "watchAccounts")
    .mockResolvedValueOnce({ trakt: null, anilist: null })
    .mockResolvedValueOnce({ id: "request", code: "X03-L21", waitMs: 12000 })
    .mockResolvedValueOnce(null);
  const view = render(<WatchConnection service="trakt" />);
  await screen.findByLabelText("Client ID");
  fill("Client ID", "public_client");
  click("Request Trakt code");
  await screen.findByText("X03-L21");
  view.unmount();
  expect(request).toHaveBeenLastCalledWith({ action: "cancel", id: "request" });
});

it("clears the token and shows a safe message on a failed sign-in", async () => {
  vi.spyOn(backend, "watchAccounts").mockResolvedValueOnce({ trakt: null, anilist: null })
    .mockRejectedValueOnce(new Error("test_token_not_for_display"));
  render(<WatchConnection service="anilist" />);
  const token = await screen.findByLabelText("AniList access token");
  fill("AniList access token", "test_token_not_for_display");
  click("Connect");
  await waitFor(() => expect(token).toHaveValue(""));
  expect(await screen.findByRole("alert")).not.toHaveTextContent("test_token_not_for_display");
});

it("accepts only AniList anime IDs and describes sparse lists without adding episodes", () => {
  expect(animeID(" 377 ")).toBe(377);
  for (const bad of ["0", "001", "1/a", "https://anilist.co/manga/7", "2147483648", "https://anilist.co.evil/anime/1"]) {
    expect(animeID(bad)).toBeUndefined();
  }
  expect(ranges([2,4,5,7,9,10,11])).toBe("2, 4–5, 7, 9–11");
});
