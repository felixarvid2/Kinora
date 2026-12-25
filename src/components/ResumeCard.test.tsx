import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { useSettings } from "@/stores/settings";
import { answerWith, defaultSettings } from "@/services/mock";
import { rememberArtwork, resumeTitle } from "@/services/resumeArtwork";
import type { PlaybackPosition } from "@/types/api";
import { ResumeCard } from "./ResumeCard";

beforeEach(() => {
  useSettings.setState({ settings: defaultSettings() });
});

function show(location: string) {
  const position: PlaybackPosition = {
    location, positionMs: 120000, durationMs: 600000, fileId: null,
    subtitleTrack: null, audioTrack: null, subtitleDelayMs: 0, audioDelayMs: 0, updatedAt: 1,
  };
  const play = vi.fn();
  render(<ResumeCard position={position} onPlay={play} />);
  return play;
}

it("keeps the original play action and progress through failed artwork requests", async () => {
  const location = "http://127.0.0.1:1234/t/token/1/0/episode.mkv";
  const backdrop = "https://example.test/background.jpg";
  const poster = "https://example.test/poster.jpg";
  await rememberArtwork(location, "Series · S02E03", ["file:///etc/hosts", backdrop, backdrop, poster]);
  const frame = vi.fn(() => "data:image/jpeg;base64,ABCD");
  answerWith("resume_thumbnail", frame);
  const play = show(location);
  const button = await screen.findByRole("button", { name: /Series · S02E03/ });
  expect(button).toHaveTextContent("2:00 of 10:00");
  expect(button.querySelector(".accent-gradient")).toHaveStyle({ width: "20%" });
  expect(screen.getByAltText("")).toHaveAttribute("src", backdrop);
  fireEvent.error(screen.getByAltText(""));
  expect(screen.getByAltText("")).toHaveAttribute("src", poster);
  expect(frame).not.toHaveBeenCalled();
  fireEvent.error(screen.getByAltText(""));
  expect(await screen.findByAltText("")).toHaveAttribute("src", "data:image/jpeg;base64,ABCD");
  fireEvent.error(screen.getByAltText(""));
  expect(screen.queryByAltText("")).toBeNull();
  fireEvent.click(button);
  expect(play).toHaveBeenCalledOnce();
});

it("shows a still for an old file and cleans common release names", async () => {
  answerWith("resume_thumbnail", () => "data:image/jpeg;base64,AA==");
  show("/Movies/Blade.Runner.2099.S01E01.720p.HEVC.x265.mkv");
  expect(await screen.findByAltText("")).toHaveAttribute("src", "data:image/jpeg;base64,AA==");
  expect(screen.getByText("Blade Runner 2099 · S01E01")).toBeInTheDocument();
  expect(resumeTitle("/Films/Dune.2021.1080p.BluRay.x264.mp4")).toBe("Dune (2021)");
  expect(resumeTitle("/Films/ed_hd.mp4")).toBe("ed_hd");
});

it("uses the Internet Archive item image for old download links", async () => {
  show("https://archive.org/download/film-id/clip.mp4?token=private");
  expect(await screen.findByAltText("")).toHaveAttribute("src", "https://archive.org/services/img/film-id");
});

it("still lets the user resume if the video is unavailable", async () => {
  const unavailable = vi.fn(() => null);
  answerWith("resume_thumbnail", unavailable);
  const play = show("/Videos/Family.mp4");
  await waitFor(() => expect(unavailable).toHaveBeenCalledOnce());
  expect(screen.queryByAltText("")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: /Family/ }));
  expect(play).toHaveBeenCalledOnce();
});

it("only tries local frames when online metadata is disabled", async () => {
  const settings = defaultSettings();
  settings.metadata.online_lookup = false;
  useSettings.setState({ settings });
  const location = "https://archive.org/download/item/video.mp4";
  await rememberArtwork(location, "Film", ["https://example.test/backdrop.jpg"]);
  const local = vi.fn(() => null);
  answerWith("resume_thumbnail", local);
  show(location);
  await waitFor(() => expect(local).toHaveBeenCalledOnce());
  expect(screen.getByText("Film")).toBeInTheDocument();
  expect(screen.queryByAltText("")).toBeNull();
});
