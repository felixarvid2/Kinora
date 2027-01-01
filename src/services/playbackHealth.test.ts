import { afterEach, expect, it, vi } from "vitest";
import {
  beginHealth, castMilestone, classifyFailure, localMilestone, observeHealth, timeline, waitingReason,
} from "./playbackHealth";
import { diagnosticSnapshot, setMeasuring, timingReport } from "./startupTimes";

afterEach(() => {
  vi.restoreAllMocks();
  setMeasuring(false);
});

const state = { idle: false, position: 100, paused: false, buffering: false, cacheSeconds: null };

it("includes provider lookup in the time to the first local frame and ignores seeks", () => {
  setMeasuring(true);
  const clock = vi.spyOn(performance, "now").mockReturnValue(4800);
  beginHealth("stream", 500);
  clock.mockReturnValue(5300);
  localMilestone("loaded");
  observeHealth({ ...state, paused: true });
  clock.mockReturnValue(5560);
  localMilestone("firstFrame");
  clock.mockReturnValue(20000);
  localMilestone("firstFrame");
  expect(timeline()).toEqual([
    { event: "play", ms: 0 }, { event: "sourceSelected", ms: 4300 }, { event: "open", ms: 4300 },
    { event: "loaded", ms: 4800 }, { event: "paused", ms: 4800 }, { event: "firstFrame", ms: 5060 },
  ]);
});

it("keeps concurrent conversion and connection separate from TV acceptance and progress", () => {
  setMeasuring(true);
  const clock = vi.spyOn(performance, "now").mockReturnValue(100);
  beginHealth("cast");
  castMilestone("prepare-start");
  clock.mockReturnValue(300);
  castMilestone("receiver");
  clock.mockReturnValue(2200);
  castMilestone("encode-ready");
  castMilestone("accepted");
  localMilestone("firstFrame");
  const cast = { ...state, castDevice: "Kitchen" };
  observeHealth(cast);
  observeHealth({ ...cast, position: 101, buffering: true });
  expect(timingReport()).not.toMatch(/progress|firstFrame|Kitchen/);
  clock.mockReturnValue(3200);
  observeHealth({ ...cast, position: 102 });
  expect(timeline().map(p => p.event)).toEqual(["cast", "connect", "preparing", "receiver",
    "encoded", "accepted", "buffering", "progress", "playing"]);
  expect(timeline()).toContainEqual({ event: "progress", ms: 3100 });
});

it("does not mistake pause, unknown buffers or a generic stall for a specific cause", () => {
  const tv = { ...state, castDevice: "TV", buffering: true };
  expect(waitingReason({ ...tv, paused: true })).toBeUndefined();
  expect(waitingReason(tv)).toBe("buffering");
  expect(waitingReason({ ...tv, cacheSeconds: 8 })).toBe("waitingForTv");
  expect(classifyFailure("Chromecast playback stalled for 30 seconds.")).toBe("failed");
  expect(classifyFailure(new Error("Translated", { cause: new Error("rd_auth") }))).toBe("accessDenied");
});

it("accepts only known markers and never records sensitive context or stale attempts", () => {
  expect(beginHealth("cast")).toBeUndefined();
  setMeasuring(true);
  const old = beginHealth("local");
  const attempt = beginHealth("cast");
  old?.fail("encoder busy");
  const secret = "Secret Title /home/me/file.mkv https://alice:pwd@private.test/key?token=abc magnet:?xt=private";
  castMilestone(secret);
  castMilestone("remux-ready");
  observeHealth({ ...state, castDevice: secret });
  attempt?.fail(new Error("Chromecast stopped responding " + secret));
  expect(diagnosticSnapshot().timeline?.map(p => p.event)).toEqual(["cast", "connect", "remuxed", "receiverLost"]);
  expect(timingReport()).not.toMatch(/Secret|file.mkv|alice|pwd|token|key|private|magnet|https|Chromecast stopped/);
  setMeasuring(false);
  setMeasuring(true);
  attempt?.fail(secret);
  expect(diagnosticSnapshot().timeline).toBeUndefined();
});

it("bounds the timeline while retaining initial timings and the most recent changes", () => {
  setMeasuring(true);
  beginHealth("local");
  localMilestone("loaded");
  localMilestone("firstFrame");
  for (let i = 0; i < 80; i++) observeHealth({ ...state, paused: i % 2 === 0 });
  expect(timeline()).toHaveLength(32);
  expect(timeline()[3]?.event).toBe("firstFrame");
  expect(timeline().at(-1)?.event).toBe("playing");
});
