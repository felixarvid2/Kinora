import { displayName, formatTime, relativeTime, trackLabel } from "./format";

describe("formatTime", () => {
  it("formats minutes and hours", () => {
    expect(formatTime(0)).toBe("0:00");
    expect(formatTime(65)).toBe("1:05");
    expect(formatTime(3725.9)).toBe("1:02:05");
  });
  it("handles bad input", () => {
    expect(formatTime(null)).toBe("0:00");
    expect(formatTime(-3)).toBe("0:00");
    expect(formatTime(Number.NaN)).toBe("0:00");
  });
});

describe("displayName", () => {
  it("strips folders and extensions", () => {
    expect(displayName("/media/Movies/Arrival (2016).mkv")).toBe("Arrival (2016)");
    expect(displayName("C:\\Videos\\clip.mp4")).toBe("clip");
    expect(displayName("https://host/live/stream%20one.m3u8?token=1")).toBe("stream one");
  });
});

describe("trackLabel", () => {
  it("combines language, title and technical details", () => {
    expect(
      trackLabel({ title: "Commentary", language: "eng", codec: "aac", channels: 2, external: false, forced: false }),
    ).toBe("English · Commentary · AAC Stereo");
    expect(trackLabel({ title: null, language: null, codec: null, channels: null, external: true, forced: true })).toBe(
      "Forced · External",
    );
  });
});

describe("relativeTime", () => {
  it("describes elapsed time", () => {
    expect(relativeTime(1000, 1030)).toBe("just now");
    expect(relativeTime(0, 7200)).toBe("2 hours ago");
    expect(relativeTime(0, 86400)).toBe("1 day ago");
  });
});
