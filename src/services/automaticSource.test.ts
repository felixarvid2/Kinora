import { beforeEach, expect, it, vi } from "vitest";
import type { PlaybackSnapshot } from "@/types/api";
import { automaticSources } from "./automaticSource";
import { parseStreams, type AddonStream } from "./openStreams";
import { defaults, learnOnProgress, learnedFormats, playPreferences, savePlayPreferences } from "./playPreferences";
import { cloudSourceKey } from "./savedStreams";

beforeEach(() => localStorage.clear());

const episode = { season: 1, episode: 2 };
const context = { episode, imdbVideo: "tt1234567:1:2", cached: () => false };
function file(name: string, extra?: Partial<AddonStream>): AddonStream {
  const filename = "Series.S01E02." + name + ".mp4";
  return { kind: "direct", quality: "", filename, url: "https://example.test/" + filename,
    container: "mp4", sourceLabel: "Example", ...extra };
}
function rd(key: string) {
  return file(key, { url: "stremio:" + key, stremio: {
    kind: "stremio", addon: "a", video: context.imdbVideo, key, filename: key, cached: true,
  } });
}

it("keeps verified and reported RD+ distinct and never includes a peer fallback", () => {
  const a = rd("a"), b = rd("b"), direct = file("direct");
  const peer = file("P2P", { kind: "torrent", url: "magnet:?xt=urn:btih:" + "a".repeat(40) });
  const list = [direct, peer, a, b];
  const choices = automaticSources(list, { ...context, verifiedKey: cloudSourceKey(b) }, defaults);
  expect(choices.map(c => c.stream)).toEqual([b, a, direct]);
  expect(choices[0]!.reason).toContain("RD+ · Verified");
  expect(choices[1]!.reason).toContain("RD+ · Reported");
  expect(automaticSources(list, context, { ...defaults, delivery: "direct" })[0]!.stream).toBe(direct);
  expect(automaticSources([peer, direct], context, { ...defaults, delivery: "cloudOnly" })).toEqual([]);
  expect(automaticSources([peer], { ...context, cached: () => true }, defaults)[0]).toMatchObject({ viaDebrid: true });
  const replay = { kind: "debrid" as const, id: "transfer", fileId: 7, filename: peer.filename };
  const hint = automaticSources([peer], { ...context, cached: () => true, replay }, defaults)[0]!;
  expect(hint.reason).toContain("Same filename as last time");
  expect(hint.reason).not.toContain("Last source");
  expect(hint.preferred).toBe(false);
});

it("scopes retries to the last cut, video and episode, deduplicates and caps at three", () => {
  const a = rd("Extended"), b = file("Extended.1080p"), c = file("Extended.720p");
  const wrong = rd("Extended.Dub");
  wrong.stremio!.video = "tt7654321:1:2";
  const replay = { ...a.stremio!, filename: a.filename };
  const choices = automaticSources([wrong, rd("Theatrical"), file("Directors.Cut"), file("Unknown"),
    file("Extended", { filename: "Wrong.S01E03.Extended" }),
    file("Extended", { url: "https://example.test/Series.S01E03.Extended.mp4" }),
    file("Extended", { url: "https://example.test/Series.S01E02.Extended%2ESample.mp4" }),
    file("Extended", { filename: "Double.1x02-03.Extended" }),
    file("Extended", { filename: "Double.S01E02E03.Extended" }),
    file("Extended", { title: "Series.S01E03" }), a, a, b, c, file("Extended.480p")],
    { ...context, replay }, defaults);
  expect(choices.map(c => c.stream)).toEqual([a, b, c]);
  expect(choices[0]!.preferred).toBe(true);
  expect(automaticSources([file("Extended"), file("Theatrical")], context, defaults)).toHaveLength(1);
  expect(automaticSources([file("Directors.Cut")], { ...context, replay }, defaults)).toEqual([]);
  expect(automaticSources([file("Plain")], { episode: null, cached: () => false }, defaults)).toEqual([]);
});

it("ranks preferences without guessing spoken language from a subtitle", () => {
  const [declared] = parseStreams([{ url: "https://example.test/Series.S01E02.English.mp4",
    audioLanguages: ["sv"], subtitles: [{ lang: "eng", url: "https://secret.test/hidden" }] }]).streams;
  expect(declared).toMatchObject({ audioLanguages: ["sv"], subtitleLanguages: ["eng"] });
  expect(JSON.stringify(declared)).not.toContain("secret");
  const named = file("Swedish"), other = file("English.Swedish.subs");
  const choose = (audio?: string, subtitles?: string) =>
    automaticSources([other, named, declared!], { ...context, audio, subtitles }, defaults)[0]!;
  expect(choose("swe", "en").stream).toBe(declared);
  expect(choose("swe", "en").reason).toMatch(/Audio listed by provider · Subtitles listed by provider/);
  expect(choose("swe").reason).toContain("Audio suggested by filename");
  expect(choose("eng").stream).toBe(other);
  expect(automaticSources([other], { ...context, audio: "sv", keepAudio: true }, defaults)).toEqual([]);
  expect(automaticSources([other], { ...context, audio: "sv", keepAudio: true }, { ...defaults, languages: false })).toHaveLength(1);
});

it("honours size even when other hints, learned formats or a replay favour a file", () => {
  const small = file("720p.SDR.Stereo", { size: 2 ** 30 });
  const large = file("2160p.DV.Atmos.HEVC", { size: 5 * 2 ** 30, container: "mkv" });
  const medium = file("1080p.HDR10.5.1", { size: 2 * 2 ** 30 });
  const list = [large, medium, small, file("Unknown")];
  const choose = (prefs: Partial<typeof defaults>) => automaticSources(list, context, { ...defaults, ...prefs })[0]?.stream;
  expect(choose({ compatibility: true })).toBe(small);
  expect(choose({ display: "sdr" })).toBe(small);
  expect(choose({ sound: "stereo" })).toBe(small);
  expect(choose({ resolution: "1080", sound: "surround" })).toBe(medium);
  expect(choose({ display: "vision" })).toBe(large);
  expect(choose({ maxGiB: "2", display: "hdr" })).toBe(medium);
  const choices = automaticSources(list, { ...context, replay: {kind: "direct", url: large.url} },
    { ...defaults, maxGiB: "1" });
  expect(choices.map(c => c.stream)).toEqual([small]);
});

it("learns only from progressing video and remembers no filenames, links or profile history after disabling", () => {
  const example = file("Private.Show.1080p");
  const sample = learnOnProgress("private", example, true, 1740)!;
  const state = { hasVideo: true, location: "private", position: 1740 } as PlaybackSnapshot;
  expect(sample({ ...state, buffering: true })).toBe(false);
  expect(sample({ ...state, paused: true })).toBe(false);
  expect(sample({ ...state, position: 2000 })).toBe(false);
  expect(learnedFormats(true)(example, true)).toBe(0);
  expect(sample({ ...state, position: 2001 })).toBe(true);
  expect(learnedFormats(true)(example, true)).toBe(1);
  expect(learnedFormats(true)(example, false)).toBe(0);
  expect(JSON.stringify(localStorage)).not.toMatch(/private|series|example\.test/i);
  savePlayPreferences({ ...defaults, learn: false });
  expect(playPreferences().learn).toBe(false);
  expect(learnedFormats(true)(example, true)).toBe(0);
});

it("uses the last sixteen formats only for ties and never relaxes an explicit filter", () => {
  const first = file("720p", { size: 2 ** 29 });
  const second = file("1080p", { size: 2 ** 31 });
  const choose = (prefs: Partial<typeof defaults> = {}) =>
    automaticSources([first, second], context, { ...defaults, ...prefs })[0]!;
  const played = (source: AddonStream) => learnOnProgress("x", source, false, 0)!({
    location: "x", position: 2, hasVideo: true,
  } as PlaybackSnapshot);
  expect(choose().stream).toBe(first);
  for (let i = 0; i < 16; i++) played(second);
  expect(choose().stream).toBe(second);
  expect(choose().reason).toContain("Similar format played before");
  expect(choose({ learn: false }).stream).toBe(first);
  expect(choose({ maxGiB: "1" }).stream).toBe(first);
  expect(choose({ resolution: "720" }).stream).toBe(first);
  played(first);
  expect(learnedFormats(true)(second, false)).toBe(15);
});

it("isolates settings and format history for two profiles on the same device", async () => {
  const profile = async (id: string) => {
    vi.stubGlobal("__KINORA_PROFILE__", id);
    vi.resetModules();
    return import("./playPreferences");
  };
  try {
    const a = await profile("profile-A");
    const format = file("1080p");
    a.savePlayPreferences({ ...defaults, resolution: "1080", delivery: "cloudOnly" });
    a.learnOnProgress("x", format, true, 0)!({ location: "x", position: 2, hasVideo: true } as PlaybackSnapshot);
    const b = await profile("profile-B");
    expect(b.playPreferences()).toEqual(defaults);
    expect(b.learnedFormats(true)(format, true)).toBe(0);
    b.savePlayPreferences({ ...defaults, resolution: "720" });
    const first = await profile("profile-A");
    expect(first.playPreferences()).toMatchObject({ resolution: "1080", delivery: "cloudOnly" });
    expect(first.learnedFormats(true)(format, true)).toBe(1);
  } finally { vi.unstubAllGlobals(); vi.resetModules(); }
});
