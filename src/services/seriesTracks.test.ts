import { beforeEach, expect, it } from "vitest";
import type { PlaybackSnapshot, Track } from "@/types/api";
import { rememberTrack, seriesTracks } from "./seriesTracks";

const episode = (n: number) => "kinora-stream://v1/demo/series/123/1/" + n;
function state(n: number) {
  return {
    location: episode(n), audioTrack: 1, subtitleTrack: 1, tracks: [
      { kind: "audio", id: 2, language: "eng" },
      { kind: "subtitle", id: 3, language: "swe", hearingImpaired: true },
    ] as Track[],
  } as PlaybackSnapshot;
}
beforeEach(() => localStorage.clear());

it("matches language aliases and SDH across episodes, even with shuffled track IDs", () => {
  rememberTrack(state(1), { type: "set_audio_track", id: 2 });
  rememberTrack(state(1), { type: "set_subtitle_track", id: 3 });
  const next = state(2);
  next.tracks = [
    { kind: "subtitle", id: 3, language: "en" },
    { kind: "subtitle", id: 4, language: "sv" },
    { kind: "subtitle", id: 5, language: "sv", hearingImpaired: true },
    { kind: "audio", id: 7, language: "en" },
  ] as Track[];
  expect(seriesTracks(next, 0)).toEqual([
    { type: "set_audio_track", id: 7 }, { type: "set_subtitle_track", id: 5 },
  ]);
  expect(seriesTracks(next, 1740)).toEqual([]);
  expect(seriesTracks({ ...next, tracks: [] }, 0)).toEqual([]);
});

it("keeps off scoped to the current provider and series", () => {
  rememberTrack(state(1), { type: "set_subtitle_track", id: null });
  expect(seriesTracks(state(2), 0)).toEqual([{ type: "set_subtitle_track", id: null }]);
  for (const location of [episode(2).replace("123", "124"), episode(2).replace("demo", "other"), "https://example.test/"]) {
    expect(seriesTracks({ ...state(2), location }, 0)).toEqual([]);
  }
});
