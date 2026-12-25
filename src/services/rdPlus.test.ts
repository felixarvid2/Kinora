import { afterEach, expect, it, vi } from "vitest";
import { backend } from "./backend";
import { parseStreams } from "./openStreams";
import { preferCached, sourceHashes, torrentHash } from "./rdPlus";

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
  expect(cached).toHaveBeenCalledWith("stremthru", [a, b, c]);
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
  expect(cached).toHaveBeenCalledWith("dmm", [a, b, c]);
});
