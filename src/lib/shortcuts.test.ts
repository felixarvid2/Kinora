import { findShortcut, keyOf, nextSpeed } from "./shortcuts";

describe("shortcuts", () => {
  it("normalises keys", () => {
    expect(keyOf({ key: "K", ctrlKey: false, metaKey: false })).toBe("k");
    expect(keyOf({ key: "o", ctrlKey: true, metaKey: false })).toBe("Ctrl+o");
    expect(keyOf({ key: "ArrowLeft", ctrlKey: false, metaKey: false })).toBe("ArrowLeft");
  });

  it("maps keys to commands", () => {
    const ctx = { seekStep: 10, volume: 100, muted: false, speed: 1, fullscreen: false };
    expect(findShortcut(" ")?.command(ctx)).toEqual({ type: "toggle_pause" });
    expect(findShortcut("ArrowLeft")?.command(ctx)).toEqual({ type: "seek_by", seconds: -10 });
    expect(findShortcut("ArrowUp")?.command({ ...ctx, volume: 148 })).toEqual({ type: "set_volume", volume: 150 });
    expect(findShortcut("q")).toBeUndefined();
  });

  it("steps through playback speeds", () => {
    expect(nextSpeed(1, 1)).toBe(1.25);
    expect(nextSpeed(1, -1)).toBe(0.75);
    expect(nextSpeed(4, 1)).toBe(4);
    expect(nextSpeed(0.25, -1)).toBe(0.25);
    expect(nextSpeed(1.1, 1)).toBe(1.25);
  });
});
