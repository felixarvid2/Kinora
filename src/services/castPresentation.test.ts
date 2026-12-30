import { afterEach, expect, it, vi } from "vitest";
import { backend } from "./backend";
import { castJumps, presentation } from "./castPresentation";
import { rememberArtwork } from "./resumeArtwork";
import type { PlaybackSnapshot } from "@/types/api";

const clip = { duration: 1800, chapters: [
  { title: "Opening", time: 23 }, { title: "Part 1", time: 87 }, { title: "Credits", time: 1720 },
] };
const markers = { intro: null, outro: null, post_credits: { start_ms: 1780000, end_ms: 1800000 } };
afterEach(() => vi.restoreAllMocks());

it("offers real chapters only, stopping at post-credits and retaining EOF", () => {
  expect(castJumps(clip, markers)).toEqual([
    { kind: "intro", start: 23, end: 87 }, { kind: "credits", start: 1720, end: 1780 },
  ]);
  expect(castJumps(clip, null).at(-1)?.end).toBe(1798);
  expect(castJumps({ duration: 1800, chapters: [] }, null)).toEqual([]);
});

it("never includes a signed artwork URL, hides episode stills, and respects offline metadata", async () => {
  const location = "kinora-stream://v1/demo/series/tt1234567/1/1";
  const poster = "https://images.metahub.space/poster/medium/tt1234567/img.jpg";
  await rememberArtwork(location, "Series", [
    "https://image.tmdb.org/t/p/w500/a.jpg?token=secret", "http://192.168.3.1/secret",
    "https://images.metahub.space/episode/small/tt1234567/1/1/img.jpg", poster,
  ]);
  const settings = structuredClone(await backend.getSettings());
  settings.interface.hide_spoilers = true;
  settings.metadata.online_lookup = false;
  const lookup = vi.spyOn(backend, "streamSegments").mockResolvedValue(markers);
  const snapshot = { ...clip, location } as PlaybackSnapshot;
  expect(await presentation(snapshot, settings)).toEqual({presentation:{jumps:castJumps(clip,null)}});
  expect(lookup).not.toHaveBeenCalled();
  settings.metadata.online_lookup = true;
  const output = await presentation(snapshot, settings);
  expect(output).toEqual({presentation:{artwork:poster, jumps:castJumps(clip,markers)}});
  expect(JSON.stringify(output)).not.toContain("secret");
  await presentation(snapshot, settings);
  expect(lookup).toHaveBeenCalledOnce();
});

it("keeps ready artwork and chapter skips if the marker service takes longer than the Cast budget", async () => {
  const location = "kinora-stream://v1/demo/series/tt1234567/2/5";
  const poster = "https://images.metahub.space/poster/medium/tt1234567/img.jpg";
  await rememberArtwork(location, "Series", [poster]);
  const settings = structuredClone(await backend.getSettings());
  settings.metadata.online_lookup = true;
  let finish!: (value: typeof markers) => void;
  const lookup = new Promise<typeof markers>(resolve => { finish = resolve; });
  const request = vi.spyOn(backend, "streamSegments").mockReturnValue(lookup);
  vi.useFakeTimers();
  try {
    const result = presentation({ ...clip, location } as PlaybackSnapshot, settings);
    await vi.advanceTimersByTimeAsync(450);
    expect(await result).toEqual({presentation:{artwork:poster, jumps:castJumps(clip,null)}});
    expect(request).toHaveBeenCalledOnce();
    expect(vi.getTimerCount()).toBe(0);
  } finally {
    finish(markers);
    vi.useRealTimers();
  }
});

it("does not bypass spoiler hiding for a direct Archive link", async () => {
  const location = "https://archive.org/download/example/film.mp4";
  const settings = structuredClone(await backend.getSettings());
  settings.metadata.online_lookup = true;
  settings.interface.hide_spoilers = true;
  const result = await presentation({ ...clip, location } as PlaybackSnapshot, settings);
  expect(result.presentation?.artwork).toBeUndefined();
});
