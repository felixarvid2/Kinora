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
