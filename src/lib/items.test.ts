import { artShape, episodeCode, formatRuntime, hueOf, progressOf, resolutionLabel } from "./items";

describe("item helpers", () => {
  it("formats episode codes", () => {
    expect(episodeCode({ seasonNumber: 1, episodeNumber: 3, episodeNumberEnd: null })).toBe("S01E03");
    expect(episodeCode({ seasonNumber: 2, episodeNumber: 3, episodeNumberEnd: 4 })).toBe("S02E03–E04");
    expect(episodeCode({ seasonNumber: null, episodeNumber: null, episodeNumberEnd: null })).toBe("");
  });
  it("formats runtimes", () => {
    expect(formatRuntime(44 * 60_000)).toBe("44 min");
    expect(formatRuntime(112 * 60_000)).toBe("1 h 52 min");
    expect(formatRuntime(120 * 60_000)).toBe("2 h");
    expect(formatRuntime(221_000, "track")).toBe("3:41");
    expect(formatRuntime(null)).toBe("");
    expect(formatRuntime(5_000)).toBe("0:05");
  });
  it("labels resolutions", () => {
    expect(resolutionLabel(2160)).toBe("4K");
    expect(resolutionLabel(1080)).toBe("1080p");
    expect(resolutionLabel(800)).toBe("720p");
    expect(resolutionLabel(480)).toBe("SD");
    expect(resolutionLabel(null)).toBeNull();
  });
  it("picks art shapes and progress", () => {
    expect(artShape("movie")).toBe("poster");
    expect(artShape("album")).toBe("square");
    expect(artShape("episode")).toBe("wide");
    expect(progressOf({ positionMs: 30, runtimeMs: 60 })).toBe(0.5);
    expect(progressOf({ positionMs: null, runtimeMs: 60 })).toBeNull();
  });
  it("hashes titles to a stable hue", () => {
    expect(hueOf("Harbour Lights")).toBe(hueOf("Harbour Lights"));
    expect(hueOf("a")).not.toBe(hueOf("b"));
    expect(hueOf("x")).toBeGreaterThanOrEqual(0);
    expect(hueOf("x")).toBeLessThan(360);
  });
});

import { formatBitrate, formatBytes } from "./items";

describe("size formatting", () => {
  it("formats bytes and bitrates", () => {
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(1536)).toBe("1.5 KB");
    expect(formatBytes(4_200_000_000)).toBe("3.9 GB");
    expect(formatBitrate(8_000_000)).toBe("8.0 Mb/s");
    expect(formatBitrate(320_000)).toBe("320 kb/s");
    expect(formatBitrate(null)).toBe("");
  });
});
