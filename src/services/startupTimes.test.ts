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
