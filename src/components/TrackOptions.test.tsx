import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { prepareLanguage, setLanguage } from "@/i18n";
import { backend } from "@/services/backend";
import { preferences, rememberTrack } from "@/services/seriesTracks";
import type { PlaybackSnapshot, Track } from "@/types/api";
import { TrackSamples, TrackScope, trackSummary } from "./TrackOptions";

const location = "kinora-stream://v1/demo/series/123/1/1";
const tracks = [1, 2].map(id => ({ id, kind: "subtitle", language: "und", codec: "subrip" } as Track));
const s = { location, tracks, paused: true } as PlaybackSnapshot;

afterEach(() => {
  setLanguage("en");
  localStorage.clear();
  vi.restoreAllMocks();
});

it("shows language and role in Swedish even when only the title names the variant", async () => {
  await prepareLanguage("sv");
  setLanguage("sv");
  expect(trackSummary({ ...tracks[0]!, language: "swe" })).toBe("Svenska · Vanlig text");
  expect(trackSummary({ ...tracks[1]!, language: "eng", title: "SDH" })).toBe("Engelska · Hörselskadade");
  expect(trackSummary({ ...tracks[1]!, kind: "audio", title: "Svenskt tal · Dubbning" })).toBe("Svenska · Dubbning");
});

it("saves only changes made with episode scope and allows clearing them", async () => {
  render(<TrackScope s={s} />);
  const label = await screen.findByText("Save changes for this episode only");
  fireEvent.click(label);
  await screen.findByText(/Turn off to clear/);
  rememberTrack(s, { type: "set_audio_delay", seconds: -1 });
  expect(preferences(location).override?.audioDelay).toBe(-1);
  expect(preferences(location + "2").audioDelay).toBeUndefined();
  fireEvent.click(label);
  await waitFor(() => expect(preferences(location).override).toBeUndefined());
});

it("shows a sample only on demand without switching the selected track", async () => {
  const request = vi.spyOn(backend, "playbackSample").mockResolvedValue(
    new TextEncoder().encode("WEBVTT\n\n00:03.123 --> 00:04.123\n<i>Hej!</i>\n").buffer);
  const player = vi.spyOn(backend, "player");
  const { rerender } = render(<TrackSamples s={s} kind="subtitle" />);
  expect(request).not.toHaveBeenCalled();
  fireEvent.click(screen.getByText("Preview #2"));
  expect(await screen.findByText("#2 · Hej!")).toBeVisible();
  expect(request).toHaveBeenCalledWith(location, { kind: "subtitle", id: 2 });
  expect(player).not.toHaveBeenCalled();
  rerender(<TrackSamples s={{ ...s, tracks: tracks.slice(1) }} kind="subtitle" />);
  expect(screen.queryByText("Preview #2")).toBeNull();
});
