import { afterEach, expect, it, vi } from "vitest";
import type { PluginView, SubtitleQuery } from "@/types/api";
import { backend } from "./backend";
import { type Hit, rankSubtitles, searchProviders, subtitleProviders } from "./subtitleProviders";
import { subtitleContext } from "./subtitleMatch";
import { loadStreamPlugin } from "./streamPlugin";

vi.mock("./streamPlugin", () => ({ loadStreamPlugin: vi.fn() }));

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
});
const plugin = (id: string, stream = false) => ({ id, name: id, enabled: true, status: "running",
  kind: stream ? "stream-provider" : "subtitle-provider" } as PluginView);
const query: SubtitleQuery = { title: "Test", year: 2001, season: 1, episode: 3, fileName: "Film.S01E03.mkv", languages: ["swe", "en"] };
const hit = (name: string, language = "sv"): Hit => ({
  plugin: "a", pluginName: "a", id: name + language, name, format: "srt", language, hearingImpaired: false,
});

it("respects explicit none, running state and newly installed providers", () => {
  const all = [plugin("a"), plugin("b", true), { ...plugin("c"), enabled: false }, { ...plugin("d"), status: "disabled" as const }];
  expect(subtitleProviders(all, null).map(p => p.id)).toEqual(["a", "b"]);
  expect(subtitleProviders(all, ["b","c","d"]).map(p => p.id)).toEqual(["b"]);
  expect(subtitleProviders(all, [])).toEqual([]);
});

it("deduplicates, rejects another episode and prefers language aliases and matching releases", () => {
  const exact = hit("Film.S01E03.srt");
  const other = hit("Film.S01E03.Directors.Cut");
  const eng = hit("Film.S01E03.srt","eng");
  expect(rankSubtitles(query, [eng, other, hit("Film.S01E04"), exact, exact])).toEqual([exact, other, eng]);
  const clean = subtitleContext({ ...query, title: "https://foo/my-token/test.mkv?auth=private", fileName: "test.mkv?auth=private" }, "https://foo/bar");
  expect(clean).toMatchObject({ title: "test.mkv", fileName: "test.mkv" });
});

it("returns fast hits before a slow provider and ignores replies after closing", async () => {
  let finish!: (value: Hit[]) => void;
  vi.spyOn(backend, "searchPluginSubtitles").mockImplementation(() => new Promise<Hit[]>(resolve => { finish = resolve; }));
  const subtitles = vi.fn().mockResolvedValue({ subtitles: [
    { id: "sv", label: "sv · Film.S01E03", lang: "sv", url: "https://good/sv.vtt?key=private" },
    { id: "dup", label: "sv · Film.S01E03", lang: "sv", url: "https://good/sv.vtt?key=private" },
    { id: "bad", label: "sv · Film.S01E03", lang: "sv", url: "file:///etc/hosts" },
  ] });
  vi.mocked(loadStreamPlugin).mockResolvedValue({ info: plugin("b", true), api: { subtitles } } as unknown as Awaited<ReturnType<typeof loadStreamPlugin>>);
  const controller = new AbortController();
  const publish = vi.fn();
  const done = searchProviders([plugin("a"),plugin("b",true)], query, controller.signal, publish);
  await vi.waitFor(() => expect(publish).toHaveBeenCalledWith([expect.objectContaining({ id: "sv", format: "vtt", name: "Film.S01E03" })], []));
  expect(loadStreamPlugin).toHaveBeenCalledWith("b");
  controller.abort();
  await done;
  finish([hit("late")]);
  await Promise.resolve();
  expect(publish).toHaveBeenCalledTimes(1);
});

it("times out without starting more than three searches at once", async () => {
  vi.useFakeTimers();
  const search = vi.spyOn(backend, "searchPluginSubtitles").mockImplementation(() => new Promise(() => {}));
  const publish = vi.fn();
  const done = searchProviders(["a","b","c","d"].map(id => plugin(id)), query, new AbortController().signal, publish);
  expect(search).toHaveBeenCalledTimes(3);
  await vi.advanceTimersByTimeAsync(41000);
  await done;
  expect(publish).toHaveBeenLastCalledWith([], ["a","b","c","d"]);
});
