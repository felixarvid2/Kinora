import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { backend } from "@/services/backend";
import { FindSubtitlesDialog } from "./FindSubtitles";
import { useSettings } from "@/stores/settings";
import { defaultSettings } from "@/services/mock";
import type { PluginView } from "@/types/api";

vi.mock("@/services/streamPlugin", () => ({ loadStreamPlugin: async () => null }));

afterEach(() => {
  useSettings.setState({ settings: null });
  vi.restoreAllMocks();
});
const provider = (id: string) => ({ id, name: "Test", kind: "subtitle-provider", status: "running", enabled: true } as PluginView);

it("shows language names for saved preferences and subtitle results without exposing aliases", async () => {
  vi.spyOn(backend, "listPlugins").mockResolvedValue([provider("test")]);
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

it("only contacts the chosen plugins and keeps good results from another provider", async () => {
  const settings = defaultSettings();
  settings.subtitles.providers = ["timeout", "ok"];
  useSettings.setState({ settings });
  vi.spyOn(backend, "listPlugins").mockResolvedValue([provider("other"), provider("timeout"), provider("ok")]);
  vi.spyOn(backend, "subtitleQuery").mockResolvedValue({
    title: "Test", year: null, season: 2, episode: 3, fileName: "Film.mkv", languages: ["sv"],
  });
  const search = vi.spyOn(backend, "searchPluginSubtitles").mockImplementation(async id => {
    if (id !== "ok") throw new Error("https://private.example/?key=never-display");
    return ["Film.S02E02", "Film.S02E03"].map(name => ({
      plugin: id, pluginName: id, id: name, language: "swe", name, format: "srt", hearingImpaired: false,
    }));
  });
  const load = vi.spyOn(backend, "loadPluginSubtitle").mockResolvedValue("film.srt");
  render(<FindSubtitlesDialog open onClose={vi.fn()} />);
  expect(await screen.findByText("Film.S02E03")).toBeInTheDocument();
  expect(search.mock.calls.map(args => args[0])).toEqual(["timeout", "ok"]);
  expect(screen.queryByText(/never-display|Film.S02E02/)).toBeNull();
  expect(screen.getByText("No reply from Test")).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "Load Film.S02E03" }));
  await waitFor(() => expect(load).toHaveBeenCalledWith("ok", "Film.S02E03", expect.objectContaining({secondary: false})));
});
