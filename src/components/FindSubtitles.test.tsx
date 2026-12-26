import { render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { backend } from "@/services/backend";
import { FindSubtitlesDialog } from "./FindSubtitles";

vi.mock("@/services/streamPlugin", () => ({ loadStreamPlugin: async () => null }));

afterEach(() => vi.restoreAllMocks());

it("shows language names for saved preferences and subtitle results without exposing aliases", async () => {
  vi.spyOn(backend, "subtitleQuery").mockResolvedValue({
    title: "Test", year: null, season: null, episode: null, fileName: "Film.mkv", languages: ["sv", "swe", "eng"],
  });
  vi.spyOn(backend, "searchPluginSubtitles").mockResolvedValue([{
    plugin: "test", pluginName: "Test", id: "1", language: "swe", name: "sv · Film.srt",
    format: "srt", hearingImpaired: false,
  }]);
  render(<FindSubtitlesDialog open onClose={vi.fn()} />);
  expect(await screen.findByText("Swedish")).toBeInTheDocument();
  expect(screen.getByText(/Preferred languages: Swedish, English$/)).toBeInTheDocument();
  expect(screen.getByText("Film.srt")).toBeInTheDocument();
  expect(screen.queryByText(/\b(swe?|sv|eng)\b/i)).toBeNull();
});
