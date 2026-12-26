import { afterEach, describe, expect, it, vi } from "vitest";
import { setLanguage } from "@/i18n";
import { displayName, formatTime, relativeTime, trackLabel } from "./format";

// A fixed second, so these tests never read the clock or depend on a time zone.
const NOW = 1_700_000_000;
const minutes = (n: number) => n * 60;
const hours = (n: number) => n * 60 * 60;
const days = (n: number) => n * 60 * 60 * 24;

afterEach(() => setLanguage("en"));

describe("formatTime", () => {
  it("formats minutes and hours", () => {
    expect(formatTime(0)).toBe("0:00");
    expect(formatTime(65)).toBe("1:05");
    expect(formatTime(3725.9)).toBe("1:02:05");
  });

  it("keeps counting hours past a day", () => {
    expect(formatTime(minutes(59) + 59)).toBe("59:59");
    expect(formatTime(hours(1))).toBe("1:00:00");
    expect(formatTime(hours(23) + minutes(59) + 59)).toBe("23:59:59");
    expect(formatTime(hours(24))).toBe("24:00:00");
    expect(formatTime(hours(25) + minutes(1) + 1)).toBe("25:01:01");
    expect(formatTime(hours(100))).toBe("100:00:00");
  });

  it("drops the fraction of a second", () => {
    expect(formatTime(59.999)).toBe("0:59");
    expect(formatTime(3599.999)).toBe("59:59");
    expect(formatTime(3600.999)).toBe("1:00:00");
  });

  it("handles bad input", () => {
    expect(formatTime(null)).toBe("0:00");
    expect(formatTime(undefined)).toBe("0:00");
    expect(formatTime(-3)).toBe("0:00");
    expect(formatTime(Number.NaN)).toBe("0:00");
    expect(formatTime(Number.POSITIVE_INFINITY)).toBe("0:00");
    expect(formatTime(Number.NEGATIVE_INFINITY)).toBe("0:00");
  });

  it("does not depend on the interface language", () => {
    setLanguage("sv");
    expect(formatTime(hours(25) + minutes(1) + 1)).toBe("25:01:01");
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
  it("distinguishes subtitle tracks, even when only the codec is tagged", () => {
    const track = { kind: "subtitle", id: 3, title: null, language: "und", codec: "subrip", channels: null, external: false, forced: false };
    expect(trackLabel(track)).toBe("Unknown language · #3 · SUBRIP");
    expect(trackLabel({ ...track, language: "pt-BR" })).toContain("Portuguese");
    expect(trackLabel({ ...track, title: "English" })).toBe("English · #3 · SUBRIP");
    expect(trackLabel({ ...track, language: "sv", hearingImpaired: true })).toBe("Swedish · #3 · SDH · SUBRIP");
    expect(trackLabel({ ...track, language: "sv", hearingImpaired: true, title: "SDH" })).toBe("Swedish · #3 · SDH · SUBRIP");
    setLanguage("sv");
    expect(trackLabel({ ...track, title: "SDH", language: "swe", default: true })).toBe("svenska · #3 · SDH · SUBRIP · Standardspår");
  });

  it("hides redundant ISO aliases but keeps useful subtitle details", () => {
    const track = { kind: "subtitle", title: "swe", language: "sv", codec: "srt", channels: null, external: false, forced: false };
    expect(trackLabel(track)).toBe("Swedish · SRT");
    expect(trackLabel({ ...track, title: "SWE · SDH" })).toBe("Swedish · SDH · SRT");
    expect(trackLabel({ ...track, language: "und", title: "eng" })).toBe("English · SRT");
    expect(trackLabel({ ...track, language: "deu", title: "ger" })).toBe("German · SRT");
  });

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

  it("says just now through the first minute", () => {
    expect(relativeTime(NOW, NOW)).toBe("just now");
    expect(relativeTime(NOW - 0.5, NOW)).toBe("just now");
    expect(relativeTime(NOW - 59, NOW)).toBe("just now");
  });

  it("counts every unit, singular and plural", () => {
    expect(relativeTime(NOW - minutes(1), NOW)).toBe("1 minute ago");
    expect(relativeTime(NOW - minutes(2), NOW)).toBe("2 minutes ago");
    expect(relativeTime(NOW - hours(1), NOW)).toBe("1 hour ago");
    expect(relativeTime(NOW - hours(2), NOW)).toBe("2 hours ago");
    expect(relativeTime(NOW - days(1), NOW)).toBe("1 day ago");
    expect(relativeTime(NOW - days(2), NOW)).toBe("2 days ago");
    expect(relativeTime(NOW - days(7), NOW)).toBe("1 week ago");
    expect(relativeTime(NOW - days(14), NOW)).toBe("2 weeks ago");
    expect(relativeTime(NOW - days(30), NOW)).toBe("1 month ago");
    expect(relativeTime(NOW - days(60), NOW)).toBe("2 months ago");
    expect(relativeTime(NOW - days(365), NOW)).toBe("1 year ago");
    expect(relativeTime(NOW - days(730), NOW)).toBe("2 years ago");
  });

  it("keeps the smaller unit right before each boundary", () => {
    expect(relativeTime(NOW - (minutes(1) - 1), NOW)).toBe("just now");
    expect(relativeTime(NOW - (hours(1) - 1), NOW)).toBe("59 minutes ago");
    expect(relativeTime(NOW - (days(1) - 1), NOW)).toBe("23 hours ago");
    expect(relativeTime(NOW - (days(7) - 1), NOW)).toBe("6 days ago");
    expect(relativeTime(NOW - (days(30) - 1), NOW)).toBe("4 weeks ago");
    expect(relativeTime(NOW - (days(365) - 1), NOW)).toBe("12 months ago");
  });

  it("says just now for a clock that is ahead", () => {
    expect(relativeTime(NOW + 1, NOW)).toBe("just now");
    expect(relativeTime(NOW + days(2), NOW)).toBe("just now");
    expect(relativeTime(NOW + days(3650), NOW)).toBe("just now");
  });

  it("reads the clock in seconds", () => {
    vi.useFakeTimers();
    try {
      vi.setSystemTime(NOW * 1000);
      expect(relativeTime(NOW)).toBe("just now");
      expect(relativeTime(NOW - hours(1))).toBe("1 hour ago");
    } finally {
      vi.useRealTimers();
    }
  });

  it("says just now for a value that is not a date", () => {
    expect(relativeTime(Number.NaN, NOW)).toBe("just now");
    expect(relativeTime(Number.POSITIVE_INFINITY, NOW)).toBe("just now");
    expect(relativeTime(Number.NEGATIVE_INFINITY, NOW)).toBe("just now");
    expect(relativeTime(NOW, Number.NaN)).toBe("just now");
    expect(relativeTime(NOW, Number.POSITIVE_INFINITY)).toBe("just now");
    expect(relativeTime(NOW, Number.NEGATIVE_INFINITY)).toBe("just now");
  });

  it("counts in Swedish", () => {
    setLanguage("sv");
    expect(relativeTime(NOW, NOW)).toBe("nyss");
    expect(relativeTime(NOW - minutes(1), NOW)).toBe("för 1 minut sedan");
    expect(relativeTime(NOW - minutes(2), NOW)).toBe("för 2 minuter sedan");
    expect(relativeTime(NOW - hours(1), NOW)).toBe("för 1 timme sedan");
    expect(relativeTime(NOW - hours(2), NOW)).toBe("för 2 timmar sedan");
    expect(relativeTime(NOW - days(1), NOW)).toBe("för 1 dag sedan");
    expect(relativeTime(NOW - days(2), NOW)).toBe("för 2 dagar sedan");
    expect(relativeTime(NOW - days(7), NOW)).toBe("för 1 vecka sedan");
    expect(relativeTime(NOW - days(14), NOW)).toBe("för 2 veckor sedan");
    expect(relativeTime(NOW - days(30), NOW)).toBe("för 1 månad sedan");
    expect(relativeTime(NOW - days(60), NOW)).toBe("för 2 månader sedan");
    expect(relativeTime(NOW - days(365), NOW)).toBe("för 1 år sedan");
    expect(relativeTime(NOW - days(730), NOW)).toBe("för 2 år sedan");
  });

  it("says nyss in Swedish for a clock that is ahead or a value that is not a date", () => {
    setLanguage("sv");
    expect(relativeTime(NOW + days(2), NOW)).toBe("nyss");
    expect(relativeTime(Number.NaN, NOW)).toBe("nyss");
    expect(relativeTime(Number.NEGATIVE_INFINITY, NOW)).toBe("nyss");
  });
});
