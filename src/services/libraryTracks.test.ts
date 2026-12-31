import { afterEach, expect, it, vi } from "vitest";
import { backend } from "./backend";
import { libraryTracks } from "./libraryTracks";
import type { PlaybackSnapshot, QueueView, Track, RemoteServer } from "@/types/api";

function film(showId: number | undefined, id: number, address = "/mnt/private/" + id + ".mkv") {
  return {
    snapshot: { location: address, hasVideo: true, position: 0, audioTrack: 1, subtitleTrack: 1, tracks: [
      { kind: "audio", id: 1, language: "en" },
      { kind: "subtitle", id: 1, language: "en" },
      { kind: "subtitle", id: 2, language: "sv" },
    ] as Track[] } as PlaybackSnapshot,
    queue: { current: 0, entries: [{ location: address, itemId: id, showId }] } as QueueView,
  };
}

afterEach(() => {
  vi.restoreAllMocks();
  localStorage.clear();
});

it("remembers a language across seasons by library show ID and respects resume and other profiles' keys", async () => {
  const op = vi.spyOn(backend, "player").mockResolvedValue(undefined);
  const local = libraryTracks();
  const first = film(12, 1);
  local.observe(first);
  local.remember(first.snapshot, { type: "set_subtitle_track", id: 2 });
  await vi.waitFor(() => expect(localStorage.length).toBe(1));
  expect(JSON.stringify(localStorage)).not.toContain("private");
  const other = film(15, 2);
  local.observe(other);
  await Promise.resolve();
  expect(op).not.toHaveBeenCalled();
  const next = film(12, 3);
  next.snapshot.tracks[2]!.id = 7;
  local.observe(next);
  await vi.waitFor(() => expect(op).toHaveBeenCalledWith({ type: "set_subtitle_track", id: 7 }));
  local.observe(next);
  const resume = film(12, 4);
  resume.snapshot.position = 1740;
  local.observe(resume);
  await Promise.resolve();
  await Promise.resolve();
  expect(op).toHaveBeenCalledTimes(1);
});

it("ignores an outdated server response if playback stopped", async () => {
  const server = {id: 2, url: "https://den", createdAt: 172} as RemoteServer;
  vi.spyOn(backend, "remoteServers").mockResolvedValue([server]);
  const items = vi.spyOn(backend, "remoteItem").mockImplementation(async (_, id) => ({
    id, parentId: id === 10 ? 12 : 10, libraryId: 1, kind: id === 10 ? "season" : "episode",
  } as Awaited<ReturnType<typeof backend.remoteItem>>));
  const op = vi.spyOn(backend, "player").mockResolvedValue(undefined);
  const service = libraryTracks();
  const first = film(undefined, 20, server.url + "/api/items/20/stream");
  service.observe(first);
  service.remember(first.snapshot, { type: "set_subtitle_track", id: 2 });
  await vi.waitFor(() => expect(localStorage.length).toBe(1));
  const next = film(undefined, 21, server.url + "/api/items/21/stream");
  service.observe(next);
  service.clear();
  await vi.waitFor(() => expect(items).toHaveBeenCalledTimes(4));
  expect(op).not.toHaveBeenCalled();
  service.observe(next);
  await vi.waitFor(() => expect(op).toHaveBeenCalledTimes(1));
});
