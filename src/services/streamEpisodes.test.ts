import { describe, expect, it } from "vitest";
import { nextEpisode, similarSources } from "./streamEpisodes";
import type { AddonStream, StreamKind } from "./openStreams";

const video = (season: number, episode: number) => ({
  season, episode, title: "Test", id: `provider:${season}:${episode}`,
});
function source(kind: StreamKind, quality: string, encoding = "x264.AAC", container = "mp4"): AddonStream {
  const filename = `Show.S01E02.${quality}.${encoding}-GROUP.${container}`;
  return { kind, quality, container, filename, url: `https://test.invalid/${filename}`, sourceLabel: "Example" };
}

describe("stream episode order", () => {
  const videos = [video(2, 1), video(1, 2), video(0, 1), video(1, 1), video(0, 2)];
  it("uses the provider's episode IDs and continues through the season break", () => {
    expect(nextEpisode(videos, video(1, 1))).toEqual(video(1, 2));
    expect(nextEpisode(videos, video(1, 2))).toEqual(video(2, 1));
    expect(nextEpisode(videos, video(2, 1))).toBeUndefined();
    expect(nextEpisode(videos, video(0, 1))).toEqual(video(0, 2));
    expect(nextEpisode(videos, video(0, 2))).toBeUndefined();
    expect(nextEpisode(videos, video(5, 1))).toBeUndefined();
  });

  it("prefers the same transport, nearest resolution, codecs and container", () => {
    const wanted = source("direct", "1080p");
    const same = source("direct", "1080p");
    const otherCodec = source("direct", "1080p", "HEVC.DTS", "mkv");
    const lower = source("direct", "720p");
    const higher = source("direct", "4K");
    const alternate = source("torrent", "1080p");
    expect(similarSources(wanted, [alternate, higher, otherCodec, lower, same]))
      .toEqual([same, otherCodec, lower, higher, alternate]);
    expect(similarSources(source("torrent", "2160p"), [same, higher])).toEqual([higher, same]);
  });
});

it("ranks the playing audio above the release, quality and file language", () => {
  const previous = { ...source("torrent", "1080p", "SWE.AAC"), audioLanguage: "en-us" };
  const wrong = source("torrent", "1080p", "Swedish.ENG.Sub.AAC");
  const unknown = source("torrent", "1080p");
  const multi = source("torrent", "1080p", "Dual.Audio");
  const right = source("torrent", "720p", "ENG.AAC");
  expect(similarSources(previous, [wrong, unknown, multi, right])).toEqual([right, multi, unknown, wrong]);
});

it("uses the previous filename only for a single clear audio hint", () => {
  const sv = source("direct", "720p", "svenska");
  const en = source("direct", "1080p", "ENG");
  const previous = source("direct", "1080p", "SWE.English.Subs");
  expect(similarSources(previous, [en, sv])).toEqual([sv, en]);
  expect(similarSources({ ...previous, filename: "English.Teacher.S01E01.SWE.ENG.mkv" }, [sv, en])).toEqual([en, sv]);
  expect(similarSources({ ...previous, filename: "Swedish.Show.S01E01.1080p.ENG.SUBS.mkv" }, [sv, en])).toEqual([en, sv]);
});
