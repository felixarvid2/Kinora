import { beforeEach, describe, expect, it } from "vitest";
import { isShareAddress, isStreamUrl, nameForAddress, parseTrail } from "./Network";
import { mockCall, resetMock } from "@/services/mock";

describe("network addresses", () => {
  it("recognises stream URLs", () => {
    expect(isStreamUrl("https://example.com/a.m3u8")).toBe(true);
    expect(isStreamUrl("smb://nas/media")).toBe(true);
    expect(isStreamUrl("/home/me/film.mkv")).toBe(false);
  });

  it("suggests a name from the address", () => {
    expect(nameForAddress("smb://nas.local/media")).toBe("media on nas.local");
    expect(nameForAddress("smb://nas.local/media/Movies/")).toBe("Movies");
    expect(nameForAddress("\\\\server\\share\\TV")).toBe("TV");
    expect(nameForAddress("nas.local/media")).toBe("");
    expect(nameForAddress("https://cloud.example/remote.php/dav/files/anna/Films%20HD/")).toBe("Films HD");
    expect(nameForAddress("https://nas.local")).toBe("nas.local");
  });

  it("accepts SMB and WebDAV addresses without credentials", () => {
    expect(isShareAddress("smb://nas/media")).toBe(true);
    expect(isShareAddress("smb://nas")).toBe(false);
    expect(isShareAddress("https://nas.local/dav")).toBe(true);
    expect(isShareAddress("https://anna:pw@nas.local/dav")).toBe(false);
    expect(isShareAddress("ftp://nas/x")).toBe(false);
  });
});

describe("mock network backend", () => {
  beforeEach(() => resetMock());

  it("checks credentials, saves, browses and removes", async () => {
    await expect(mockCall("test_network_source", { uri: "smb://nas.local/media", username: "demo", password: "nope" })).rejects.toMatchObject({ kind: "invalid" });
    const s = await mockCall<{ id: number }>("add_network_source", { name: "NAS", uri: "smb://nas.local/media", username: "demo", password: "preview" });
    const l = await mockCall<{ entries: { name: string; location: string; playable: boolean }[] }>("browse_network", { id: s.id, path: "TV/Signal Fires" });
    expect(l.entries.map((e) => e.playable)).toEqual([true, true]);
    expect(l.entries[0]!.location).toBe("smb://nas.local/media/TV/Signal Fires/Signal Fires S01E01.mkv");
    await mockCall("remove_network_source", { id: s.id });
    expect(await mockCall("network_sources")).toEqual([]);
  });
});

describe("parseTrail", () => {
  it("reads the folders opened on a media server", () => {
    expect(parseTrail(JSON.stringify([["64", "Browse Folders"], ["64$0", "Movies"]]))).toEqual([
      ["64", "Browse Folders"],
      ["64$0", "Movies"],
    ]);
  });
  it("ignores anything else", () => {
    expect(parseTrail(null)).toEqual([]);
    expect(parseTrail("not json")).toEqual([]);
    expect(parseTrail('{"a":1}')).toEqual([]);
    expect(parseTrail('[["1"],["2","b"],[3,"c"]]')).toEqual([["2", "b"]]);
  });
});

describe("Kinora servers", () => {
  beforeEach(() => resetMock());

  it("builds the server's queries", async () => {
    const { remoteQuery, topKinds, needsSignIn } = await import("./RemoteServer");
    expect(topKinds("tv")).toEqual(["show"]);
    expect(topKinds("music")).toEqual(["album"]);
    expect(topKinds("home_videos")).toEqual(["movie", "video"]);
    const films = { id: 3, name: "Films", kind: "movies" as const };
    expect(remoteQuery(films, null, "")).toEqual({ sort: "title", limit: 500, libraryId: 3, kinds: ["movie", "video"] });
    expect(remoteQuery(films, null, " orchard ")).toEqual({ sort: "title", limit: 500, libraryId: 3, search: "orchard" });
    expect(remoteQuery(films, { id: 9, kind: "season" }, "x")).toEqual({ parentId: 9, sort: "number", limit: 500 });
    expect(remoteQuery(null, { id: 4, kind: "artist" }, "")).toMatchObject({ sort: "year" });
    expect(needsSignIn("Studio no longer accepts this sign-in; sign in again")).toBe(true);
    expect(needsSignIn("the server cannot be reached")).toBe(false);
  });

  it("signs in, browses, plays and removes a server in the mock", async () => {
    await expect(mockCall("add_remote_server", { name: "", address: "studio.local:8686", username: "demo", password: "nope" })).rejects.toMatchObject({ kind: "invalid" });
    await expect(mockCall("add_remote_server", { name: "", address: "http://demo:x@studio.local:8686", username: "demo", password: "preview" })).rejects.toMatchObject({ kind: "invalid" });
    const s = await mockCall<{ id: number; url: string; name: string }>("add_remote_server", { name: "", address: "studio.local:8686/", username: "demo", password: "preview" });
    expect(s.url).toBe("http://studio.local:8686");
    expect(s.name).toBe("studio.local:8686");
    const libs = await mockCall<{ id: number; kind: string }[]>("remote_libraries", { id: s.id });
    expect(libs.map((l) => l.kind)).toEqual(["movies", "tv"]);
    const seasons = await mockCall<{ items: { id: number; kind: string }[] }>("remote_items", { id: s.id, query: { parentId: 201, sort: "number" } });
    expect(seasons.items.map((i) => i.kind)).toEqual(["season"]);
    await mockCall("play_remote", { id: s.id, items: [203, 204], start: 1, titles: ["The Ferry", "Fog Signals"] });
    const queue = await mockCall<{ current: number; entries: { location: string; title: string }[] }>("queue_state");
    expect(queue.current).toBe(1);
    expect(queue.entries[1]).toMatchObject({ location: "http://studio.local:8686/api/items/204/stream", title: "Fog Signals" });
    await mockCall("remove_remote_server", { id: s.id });
    expect(await mockCall("remote_servers")).toEqual([]);
  });

  it("describes what a server's devices play", async () => {
    const { describePlaying } = await import("./RemoteServer");
    const s = await mockCall<{ id: number }>("add_remote_server", { name: "", address: "studio.local:8686", username: "demo", password: "preview" });
    const playing = await mockCall<import("@/types/api").NowPlaying[]>("remote_now_playing", { id: s.id });
    expect(describePlaying(playing[0]!)).toBe("12:34 of 47:00 · direct play · Kinora desktop");
    expect(describePlaying({ ...playing[1]!, durationMs: null, client: null })).toBe("55:01 · transcoding · unknown device");
  });

  it("keeps a streaming quality per server", async () => {
    const { streamQualityOf } = await import("./RemoteServer");
    const s = await mockCall<{ id: number; streamMaxHeight: number | null }>("add_remote_server", { name: "", address: "studio.local:8686", username: "demo", password: "preview" });
    expect(s.streamMaxHeight).toBeNull();
    expect(streamQualityOf(s)).toBe("original");
    const set = await mockCall<{ streamMaxHeight: number | null }>("set_remote_stream_quality", { id: s.id, maxHeight: 720 });
    expect(set.streamMaxHeight).toBe(720);
    expect(streamQualityOf(set)).toBe("720");
    expect(streamQualityOf({ streamMaxHeight: 900 })).toBe("720");
    expect(streamQualityOf({ streamMaxHeight: 240 })).toBe("480");
    await expect(mockCall("set_remote_stream_quality", { id: s.id, maxHeight: 10 })).rejects.toMatchObject({ kind: "invalid" });
    await mockCall("set_remote_stream_quality", { id: s.id, maxHeight: null });
    expect((await mockCall<{ streamMaxHeight: number | null }[]>("remote_servers"))[0]!.streamMaxHeight).toBeNull();
  });
});

describe("downloads", () => {
  beforeEach(() => resetMock());

  it("describes progress", async () => {
    const { describeDownload, progressOfDownload } = await import("./Downloads");
    const base = { id: 1, serverId: 1, itemId: 2, title: "Heat", subtitle: null, kind: "movie" as const, poster: null, path: "x", error: null, createdAt: 0, completedAt: null, maxHeight: null, progress: null };
    expect(progressOfDownload({ receivedBytes: 50, sizeBytes: 200, status: "downloading" })).toBe(0.25);
    expect(progressOfDownload({ receivedBytes: 50, sizeBytes: null, status: "downloading" })).toBeNull();
    expect(progressOfDownload({ receivedBytes: 0, sizeBytes: null, status: "done" })).toBe(1);
    expect(describeDownload({ ...base, sizeBytes: 2 * 1024 ** 3, receivedBytes: 1024 ** 3, status: "paused" })).toMatch(/^Paused · 1(\.0)? GB of 2(\.0)? GB$/);
    expect(describeDownload({ ...base, sizeBytes: null, receivedBytes: 0, status: "failed", error: "the server answered 502" })).toBe("Failed · the server answered 502");
    const small = { ...base, maxHeight: 720, progress: 0.4, sizeBytes: null, receivedBytes: 9_000_000, status: "downloading" as const };
    expect(describeDownload({ ...small, status: "queued" })).toBe("Queued");
    expect(describeDownload({ ...small, status: "queued" }, true)).toBe("Waiting for Wi-Fi");
    expect(progressOfDownload(small)).toBe(0.4);
    expect(describeDownload(small)).toBe("720p · The server is converting it · 40 %");
    expect(describeDownload({ ...small, status: "paused" })).toBe("720p · Paused · starts over when resumed");
  });

  it("downloads, plays and removes a copy in the mock", async () => {
    const s = await mockCall<{ id: number }>("add_remote_server", { name: "", address: "studio.local:8686", username: "demo", password: "preview" });
    await expect(mockCall("download_item", { id: s.id, item: 201 })).rejects.toMatchObject({ kind: "invalid" });
    const d = await mockCall<{ id: number; status: string }>("download_item", { id: s.id, item: 101 });
    expect(d.status).toBe("done");
    await expect(mockCall("download_item", { id: s.id, item: 101 })).rejects.toMatchObject({ kind: "invalid" });
    const small = await mockCall<{ path: string; maxHeight: number }>("download_item", { id: s.id, item: 102, maxHeight: 480 });
    expect(small).toMatchObject({ maxHeight: 480 });
    expect(small.path).toMatch(/-480p\.mp4$/);
    await mockCall("play_download", { id: d.id });
    const queue = await mockCall<{ entries: { location: string; title: string }[] }>("queue_state");
    expect(queue.entries[0]).toMatchObject({ title: "Lanterns at Low Tide" });
    await mockCall("remove_download", { id: d.id });
    await mockCall("remove_download", { id: 2 });
    expect(await mockCall("downloads")).toEqual([]);
  });
});
