import { afterEach, expect, it, vi } from "vitest";
import { backend } from "./backend";
import { parseStreams } from "./openStreams";
import { availability, preferCached, sourceHashes, torrentHash } from "./rdPlus";

afterEach(() => vi.restoreAllMocks());

const magnet = (hash: string) => "magnet:?xt=urn:btih:" + hash;
const a = "a".repeat(40);
const b = "b".repeat(40);
const c = "c".repeat(40);
const streams = parseStreams([a, b, c].map((hash) => ({ url: magnet(hash) }))).streams;

it("normalizes hex and base32 BTIH, strips trackers and deduplicates hashes", () => {
  const list = parseStreams([
    { url: magnet(a.toUpperCase()) + "&tr=private" },
    { url: magnet(a) + "&dn=filename" },
    { url: "magnet:?xt=urn:btmh:ignored&xt=urn%3Abtih%3A" + b },
    { url: magnet("invalid") },
    { url: "https://example.test/a.torrent" },
  ]).streams;
  expect(sourceHashes(list)).toEqual([a, b]);
  expect(torrentHash({ kind: "torrent", url: magnet("AEBAGBAFAYDQQCIKBMGA2DQPCAIREEYU") }))
    .toBe("0102030405060708090a0b0c0d0e0f1011121314");
});

it("prioritizes reported hits without changing the similarity order within groups", async () => {
  vi.spyOn(backend, "debridProvider").mockResolvedValue("stremthru");
  const cached = vi.spyOn(backend, "debridCached").mockResolvedValue([c, b]);
  const result = await preferCached(streams, new AbortController().signal);
  expect(cached).toHaveBeenCalledWith("stremthru", [a, b, c], expect.any(AbortSignal));
  expect(result).toEqual([streams[1], streams[2], streams[0]]);
});

it("skips disabled lookups and never sends an RD token to compensate for a DMM failure", async () => {
  vi.spyOn(backend, "debridProvider").mockResolvedValueOnce("off").mockResolvedValue("dmm");
  const cached = vi.spyOn(backend, "debridCached").mockRejectedValue(new Error("rd_plus_auth"));
  const { signal } = new AbortController();
  expect(await preferCached(streams, signal)).toBe(streams);
  expect(cached).not.toHaveBeenCalled();
  expect(await preferCached(streams, signal)).toBe(streams);
  expect(cached).toHaveBeenCalledOnce();
  expect(cached).toHaveBeenCalledWith("dmm", [a, b, c], expect.any(AbortSignal));
});

it("starts RD+ checks immediately and shares overlapping requests only on the same connection", async () => {
  const connection = { provider: "dmm" as const };
  const lookup = vi.spyOn(backend, "debridCached").mockResolvedValue([b]);
  const first = availability(connection, [a, b]);
  expect(lookup).toHaveBeenCalledWith("dmm", [a, b]);
  const second = availability(connection, [b, c]);
  expect(lookup).toHaveBeenLastCalledWith("dmm", [c]);
  expect(await first).toEqual(new Set([b]));
  expect(await second).toEqual(new Set([b]));
  await availability(connection, [a, b, c]);
  expect(lookup).toHaveBeenCalledTimes(2);
  await availability({ ...connection }, [a, b]);
  expect(lookup).toHaveBeenCalledTimes(3);
});

it("expires negative reports early and permits retry after errors", async () => {
  const connection = { provider: "stremthru" as const };
  const time = vi.spyOn(Date, "now").mockReturnValue(1000);
  const lookup = vi.spyOn(backend, "debridCached").mockRejectedValueOnce(new Error("rd_plus_limit"))
    .mockResolvedValueOnce([b]).mockResolvedValue([a, b]);
  await expect(availability(connection, [a, b])).rejects.toThrow("rd_plus_limit");
  expect(await availability(connection, [a, b])).toEqual(new Set([b]));
  time.mockReturnValue(17000);
  expect(await availability(connection, [a, b])).toEqual(new Set([a, b]));
  expect(lookup).toHaveBeenLastCalledWith("stremthru", [a]);
  time.mockReturnValue(90000);
  await availability(connection, [a, b]);
  expect(lookup).toHaveBeenLastCalledWith("stremthru", [a, b]);
});

it("never reuses an aborted title lookup even if the new episode has the same pack hash", async () => {
  const connection = { provider: "dmm" as const };
  const old = new AbortController();
  const next = new AbortController();
  const lookup = vi.spyOn(backend, "debridCached").mockImplementationOnce(async (_, __, signal) =>
    new Promise(resolve => signal!.addEventListener("abort", () => resolve([a]), {once: true})))
    .mockResolvedValueOnce([]);
  const first = availability(connection, [a], old.signal);
  old.abort();
  const second = availability(connection, [a], next.signal);
  await expect(first).rejects.toMatchObject({name: "AbortError"});
  expect(await second).toEqual(new Set());
  expect(lookup).toHaveBeenCalledTimes(2);
  expect(await availability(connection, [a], next.signal)).toEqual(new Set());
  expect(lookup).toHaveBeenCalledTimes(2);
});
