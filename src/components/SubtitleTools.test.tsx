import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { backend } from "@/services/backend";
import { defaultSettings, mockCall } from "@/services/mock";
import { usePlayer } from "@/stores/player";
import { useSettings } from "@/stores/settings";
import { SubtitleTools } from "./SubtitleTools";

const open = () => {
  const close = vi.fn();
  const view = render(<SubtitleTools s={usePlayer.getState().snapshot!} onClose={close} />);
  return {close,view};
};
const address = "https://my-service.example/translate";
beforeEach(async () => {
  await mockCall("player_open", {location:"/film.mkv",resume:false});
  await mockCall("player_command",{command:{type:"pause"}});
  usePlayer.setState({snapshot: await backend.playerState()});
  useSettings.setState({settings:defaultSettings()});
});
afterEach(() => {
  vi.restoreAllMocks();
  usePlayer.setState({ snapshot: null });
  useSettings.setState({ settings: null });
});

it("only applies a suggested absolute delay on request, and keeps translation opt-in", async () => {
  const request = vi.spyOn(backend,"subtitleTool").mockResolvedValue(-1640);
  const player = vi.spyOn(backend,"player").mockResolvedValue();
  open();
  expect(screen.queryByText("Send text and translate")).toBeNull();
  expect(request).not.toHaveBeenCalled();
  fireEvent.click(screen.getByText("Match to audio"));
  expect(await screen.findByText("Suggested delay -1640 ms")).toBeInTheDocument();
  expect(player).not.toHaveBeenCalled();
  fireEvent.click(screen.getByText("Apply delay"));
  expect(player).toHaveBeenCalledWith({type:"set_subtitle_delay",seconds:-1.64});
});

it("sends a confirmed address and track choice, cancels and ignores late replies", async () => {
  const settings = defaultSettings();
  settings.subtitles.translation_endpoint = address;
  useSettings.setState({ settings });
  let finish!: () => void;
  const job = vi.spyOn(backend,"subtitleTool").mockImplementation((_target,_id,_action,_signal,progress) => {
    progress(15);
    return new Promise(resolve => {finish = () => resolve(null);});
  });
  const { close } = open();
  expect(screen.getByText(/my-service.example/)).toBeVisible();
  expect(job).not.toHaveBeenCalled();
  fireEvent.click(screen.getByText("Send text and translate"));
  expect(await screen.findByText(/15%/)).toBeVisible();
  expect(job.mock.calls[0]!.slice(0,3)).toEqual([
    {location:"/film.mkv",secondary:true}, 1, {type:"translate",address},
  ]);
  fireEvent.click(screen.getByText("Cancel"));
  expect(job.mock.calls[0]![3].aborted).toBe(true);
  await act(async () => { finish(); });
  expect(close).toHaveBeenCalledTimes(1);
});

it("leaves the manual controls usable on uncertain speech and closes when an episode changes", async () => {
  vi.spyOn(backend,"subtitleTool").mockRejectedValue(new Error("not certain"));
  const {view,close} = open();
  fireEvent.click(screen.getByText("Match to audio"));
  expect(await screen.findByRole("alert")).toHaveTextContent("No reliable match");
  expect(screen.getByText("+100 ms")).toBeEnabled();
  view.rerender(<SubtitleTools s={{...usePlayer.getState().snapshot!, location:"next"}} onClose={close} />);
  await waitFor(() => expect(close).toHaveBeenCalled());
});
