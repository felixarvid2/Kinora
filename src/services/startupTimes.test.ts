import { expect, it, vi } from "vitest";
import { trackAttempt, countFailure, observeCast, castRetry, timingReport, castHistory, measureStartup, setMeasuring, startupTimes } from "./startupTimes";

it("records only opted-in samples and drops late results when reset", () => {
  const clock = vi.spyOn(performance, "now").mockReturnValue(400);
  try {
    measureStartup("HTTPS")();
    expect(startupTimes().samples).toHaveLength(0);
    setMeasuring(true);
    const record = measureStartup("BitTorrent");
    clock.mockReturnValue(700);
    record();
    expect(startupTimes().samples).toEqual([{ category: "BitTorrent", ms: 300 }]);
    const old = measureStartup("Stremio");
    setMeasuring(false);
    setMeasuring(true);
    old();
    expect(startupTimes().samples).toHaveLength(0);
    for (let i = 0; i < 30; i++) measureStartup("Real-Debrid")();
    expect(startupTimes().samples).toHaveLength(20);
  } finally {
    setMeasuring(false);
    clock.mockRestore();
  }
});

it("counts Cast phases once, including retries, without recording arbitrary event text", () => {
  const clock = vi.spyOn(performance, "now").mockReturnValue(0);
  try {
    setMeasuring(true);
    const record = measureStartup("Chromecast");
    clock.mockReturnValue(20);
    record("receiver");
    clock.mockReturnValue(100);
    record("video");
    clock.mockReturnValue(120);
    record("https://example.test/secret");
    clock.mockReturnValue(450);
    record("load");
    clock.mockReturnValue(500);
    record("fallback");
    clock.mockReturnValue(600);
    record("load");
    clock.mockReturnValue(720);
    record();
    record();
    expect(startupTimes().samples).toEqual([{
      category: "Chromecast", ms: 720,
      stages: { connect: 20, receiver: 80, video: 350, load: 170, fallback: 100 },
    }]);
  } finally {
    setMeasuring(false);
    clock.mockRestore();
  }
});

it("counts distinct waits without including pauses or identifying media and receivers", () => {
  const clock = vi.spyOn(performance, "now").mockReturnValue(0);
  const state = { castDevice: "Bedroom", castServer: "NAS", location: "https://private/key", position: 720,
    paused: false, idle: false, buffering: false };
  try {
    setMeasuring(true);
    observeCast(state);
    clock.mockReturnValue(200);
    observeCast({ ...state, position: 720.5 });
    clock.mockReturnValue(300);
    observeCast({ ...state, buffering: true });
    castRetry();
    clock.mockReturnValue(400);
    observeCast({ ...state, buffering: true });
    clock.mockReturnValue(800);
    observeCast({ ...state, paused: true, buffering: true });
    clock.mockReturnValue(120800);
    observeCast({ ...state, paused: true, buffering: true });
    expect(castHistory()).toEqual([{ route: "server", waits: 1, retries: 1, waitMs: 500, firstProgressMs: 200 }]);
    expect(timingReport()).not.toMatch(/Bedroom|NAS|private|key|720/);
    setMeasuring(false);
    expect(castHistory()).toEqual([]);
  } finally { setMeasuring(false); clock.mockRestore(); }
});

it("exports fixed failure counters only for the current measurement session", () => {
  const late = trackAttempt();
  countFailure("streamStart");
  setMeasuring(true);
  try {
    late("castStart");
    trackAttempt()("sourceUnavailable");
    countFailure("castSubtitles");
    countFailure("castSubtitles");
    expect(JSON.parse(timingReport())).toEqual({
      startup: [], cast: [], failures: { sourceUnavailable: 1, castSubtitles: 2 },
    });
  } finally { setMeasuring(false); }
  expect(JSON.parse(timingReport()).failures).toEqual({});
});
