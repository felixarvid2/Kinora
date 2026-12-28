import { expect, it, vi } from "vitest";
import { measureStartup, setMeasuring, startupTimes } from "./startupTimes";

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
