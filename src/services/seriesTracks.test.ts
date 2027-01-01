import { beforeEach, expect, it } from "vitest";
import type { PlaybackSnapshot, Track } from "@/types/api";
import { nextTracks, preferenceKeys, preferences, setEpisodeScope, rememberPlayedAudio, rememberTrack, seriesTracks } from "./seriesTracks";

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
  expect(seriesTracks(next, 1740)).toEqual([{ type: "set_audio_track", id: 7 }]);
  expect(seriesTracks({ ...next, tracks: [] }, 0)).toEqual([]);
});

it("keeps off scoped to the current provider and series", () => {
  rememberTrack(state(1), { type: "set_subtitle_track", id: null });
  expect(seriesTracks(state(2), 0)).toEqual([{ type: "set_subtitle_track", id: null }]);
  for (const location of [episode(2).replace("123", "124"), episode(2).replace("demo", "other"), "https://example.test/"]) {
    expect(seriesTracks({ ...state(2), location }, 0)).toEqual([]);
  }
});

it("chooses a main audio track by title and regional alias without disturbing a resumed subtitle", () => {
  const next = state(2);
  next.tracks = [
    { kind: "audio", id: 1, language: "deu" },
    { kind: "audio", id: 2, language: "swe", title: "Director commentary" },
    { kind: "audio", id: 5, language: "und", title: "Svenska 5.1" },
    { kind: "subtitle", id: 6, language: "sv" },
  ] as Track[];
  rememberTrack(state(1), { type: "set_subtitle_track", id: null });
  expect(seriesTracks(next, 800, "sv-se")).toEqual([{ type: "set_audio_track", id: 5 }]);
  expect(seriesTracks(next, 800, "ja")).toEqual([]);
});

it("carries explicit timing into a new episode and respects its checkpoint on resume", () => {
  rememberTrack(state(1), { type: "set_audio_delay", seconds: -0.2 });
  rememberTrack(state(1), { type: "set_subtitle_delay", seconds: 1.5 });
  expect(seriesTracks(state(2), 0)).toEqual([
    { type: "set_audio_delay", seconds: -0.2 },
    { type: "set_subtitle_delay", seconds: 1.5 },
  ]);
  expect(seriesTracks(state(2), 720)).toEqual([]);
  expect(seriesTracks({ ...state(2), audioDelay: -0.2, subtitleDelay: 1.5 }, 0)).toEqual([]);
});

it("distinguishes forced and SDH titles when the container omits the flags", () => {
  rememberTrack(state(1), { type: "set_subtitle_track", id: 3 });
  const next = state(2);
  next.tracks = [
    { kind: "subtitle", id: 4, language: "sv", title: "Forced" },
    { kind: "subtitle", id: 5, language: "sv", title: "Svenska" },
    { kind: "subtitle", id: 6, language: "sv", title: "Svenska [SDH]" },
  ] as Track[];
  expect(seriesTracks(next, 0)).toEqual([{ type: "set_subtitle_track", id: 6 }]);
  next.tracks.pop();
  expect(seriesTracks(next, 0)).toEqual([{ type: "set_subtitle_track", id: 5 }]);
  next.tracks.pop();
  expect(seriesTracks(next, 0)).toEqual([]);
});

it("keeps a regional subtitle and SDH variant without confusing other dialects or forced text", () => {
  const first = state(1);
  first.tracks = [{ kind: "subtitle", id: 1, language: "pob", title: "Closed captions" }] as Track[];
  rememberTrack(first, { type: "set_subtitle_track", id: 1 });
  const next = state(2);
  next.tracks = [
    { kind: "subtitle", id: 4, language: "pt-PT", title: "CC" },
    { kind: "subtitle", id: 5, language: "pt-BR", title: "Signs & Songs [SDH]" },
    { kind: "subtitle", id: 6, language: "por", hearingImpaired: true },
    { kind: "subtitle", id: 7, language: "por_BR", title: "Hearing impaired" },
  ] as Track[];
  expect(seriesTracks(next, 0)).toEqual([{ type: "set_subtitle_track", id: 7 }]);
  next.tracks.pop();
  expect(seriesTracks(next, 0)).toEqual([{ type: "set_subtitle_track", id: 6 }]);
  next.tracks.pop();
  expect(seriesTracks(next, 0)).toEqual([]);
});

it("distinguishes audio description, dialogue and commentary for a film after a source change", () => {
  const film = { ...state(1), location: "kinora-stream://v1/demo/movie/123" };
  film.tracks = [{ kind: "audio", id: 2, language: "eng", title: "Audio Description" }] as Track[];
  rememberTrack(film, { type: "set_audio_track", id: 2 });
  film.tracks = [
    { kind: "audio", id: 1, language: "en" },
    { kind: "audio", id: 2, language: "eng", title: "Commentary" },
    { kind: "audio", id: 6, language: "en", title: "AD" },
  ] as Track[];
  expect(seriesTracks(film, 720)).toEqual([{ type: "set_audio_track", id: 6 }]);
  expect(seriesTracks({ ...film, location: episode(1) }, 720)).toEqual([]);
  expect(seriesTracks({ ...film, location: film.location + "4" }, 720)).toEqual([]);
});

it("remembers a played default only for that episode and prioritises it on resume", () => {
  const first = state(1);
  first.audioTrack = 2;
  rememberPlayedAudio(first);
  const resumed = { ...first, audioTrack: 1 };
  expect(seriesTracks(resumed, 720, "sv")).toEqual([{ type: "set_audio_track", id: 2 }]);
  expect(seriesTracks(state(2), 0)).toEqual([]);
  expect(seriesTracks(resumed, 0, "sv")).toEqual([]);
});

it("disables a forced-only default instead of using it for the full dialogue", () => {
  rememberTrack(state(1), { type: "set_subtitle_track", id: 3 });
  const next = state(2);
  next.tracks = [{ kind: "subtitle", id: 1, language: "sv", forced: true }] as Track[];
  expect(seriesTracks(next, 0)).toEqual([{ type: "set_subtitle_track", id: null }]);
});

it("uses an explicit audio choice even on resume and leaves the saved preference intact", () => {
  const next = state(1);
  next.tracks.push({ kind: "audio", id: 8, language: "swe" } as Track);
  rememberTrack(next, { type: "set_audio_track", id: 2 });
  expect(seriesTracks(next, 720, undefined, { requestedAudio: "sv" }))
    .toEqual([{ type: "set_audio_track", id: 8 }]);
  expect(seriesTracks(next, 720)).toEqual([{ type: "set_audio_track", id: 2 }]);
});

it("restores both languages by identity, including on resume, without duplicates", () => {
  const first = state(1);
  first.tracks.push({kind: "subtitle", id: 1, language: "eng"} as Track);
  rememberTrack(first, {type: "set_subtitle_track", id: 3});
  rememberTrack(first, {type: "set_secondary_subtitle_track", id: 1});
  const next = state(2);
  next.tracks = [
    {kind: "subtitle", id: 1, language: "fr"},
    {kind: "subtitle", id: 7, language: "sv", hearingImpaired: true},
    {kind: "subtitle", id: 4, language: "en"},
  ] as Track[];
  const both = [{ type: "set_subtitle_track", id: 7 }, { type: "set_secondary_subtitle_track", id: 4 }];
  expect(seriesTracks(next, 0)).toEqual(both);
  expect(seriesTracks({ ...next, subtitleTrack: 7 }, 1740)).toEqual(both.slice(1));
  expect(seriesTracks({ ...next, subtitleTrack: 4 }, 1740)).toEqual([]);
  expect(seriesTracks({ ...next, subtitleTrack: null }, 1740)).toEqual([]);
  expect(seriesTracks({ ...next, tracks: next.tracks.slice(0, 2) }, 0)).toEqual(both.slice(0, 1));
  rememberTrack(first, { type: "set_subtitle_track", id: null });
  expect(seriesTracks(next, 0)).toEqual([{type: "set_subtitle_track", id: null}]);
});

it("keeps a dubbed audio exception, forced text and delays on one episode only", () => {
  const first = state(1);
  rememberTrack(first, { type: "set_audio_track", id: 2 });
  rememberTrack(first, { type: "set_subtitle_track", id: null });
  rememberTrack(first, { type: "set_audio_delay", seconds: -0.5 });
  const special = state(2);
  const scope = preferenceKeys(special.location)!;
  setEpisodeScope(scope, true);
  special.tracks.push(...[
    { kind: "audio", id: 1, title: "Svenskt tal · Dubbning" },
    { kind: "subtitle", id: 1, language: "sv", title: "Forced" },
  ] as Track[]);
  rememberTrack(special, { type: "set_audio_track", id: 1 });
  rememberTrack(special, { type: "set_subtitle_track", id: 1 });
  rememberTrack(special, { type: "set_audio_delay", seconds: 0 });
  rememberTrack(special, { type: "set_subtitle_delay", seconds: 1.25 });
  const replacement = { ...special, audioDelay: 3, subtitleDelay: 4, tracks: [
    { ...special.tracks[0]!, kind: "audio", id: 1, language: "sv" },
    { kind: "audio", id: 4, language: "sv", title: "Commentary" },
    { kind: "audio", id: 5, language: "sv", title: "Dubbed", visualImpaired: true },
    { kind: "audio", id: 9, language: "swe", title: "Dubbed" },
    { kind: "subtitle", id: 1, language: "sv" },
    { kind: "subtitle", id: 7, language: "swe", forced: true },
  ] as Track[] };
  for (const at of [0, 1740]) expect(seriesTracks(replacement, at, "en", { subtitle: null })).toEqual([
    { type: "set_audio_track", id: 9 }, { type: "set_audio_delay", seconds: 0 },
    { type: "set_subtitle_delay", seconds: 1.25 }, { type: "set_subtitle_track", id: 7 },
  ]);
  const carry = nextTracks({ ...special, subtitleDelay: 1.25 });
  expect(carry.audio?.language).toBe("en");
  expect(carry.subtitle).toBeNull();
  expect(carry.audioDelay).toBe(-0.5);
  expect(carry.subtitleDelay).toBeUndefined();
  expect(preferences(episode(3)).override).toBeUndefined();
  setEpisodeScope(scope, false);
  expect(preferences(episode(2)).audio?.language).toBe("en");
  expect(preferences(episode(2)).override).toBeUndefined();
});

it("remembers subtitle off as an exception even with two incoming subtitle tracks", () => {
  rememberTrack(state(1), { type: "set_subtitle_track", id: 3 });
  setEpisodeScope(preferenceKeys(episode(2))!, true);
  rememberTrack(state(2), { type: "set_subtitle_track", id: null });
  expect(seriesTracks(state(2), 300, undefined, preferences(episode(1))))
    .toEqual([{ type: "set_subtitle_track", id: null }]);
  expect(seriesTracks(state(3), 0)).toEqual([{ type: "set_subtitle_track", id: 3 }]);
});

it("rematches live subtitles on a same-episode switch but keeps the next episode's own checkpoint", () => {
  const prior = { ...state(1), subtitleTrack: 3 };
  const next = state(1);
  next.tracks[1]!.id = 7;
  const carry = nextTracks(prior);
  expect(seriesTracks(next, 720, undefined, { ...carry, sameEpisode: true }))
    .toContainEqual({ type: "set_subtitle_track", id: 7 });
  expect(seriesTracks({ ...next, location: episode(2) }, 720, undefined, carry)).toEqual([]);
});
