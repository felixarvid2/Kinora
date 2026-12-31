import { afterEach, expect, it, vi } from "vitest";
import { renderHook } from "@testing-library/react";
import * as bridge from "./backend";
import { emit } from "./mock";
import { backend } from "./backend";
import { chooseProfile, chooseSync, enabledFor, syncNow, useCatalogueSync } from "./catalogueSync";
const a = { id:1, username:"Ada",url:"https://kinora.test",createdAt:1, name:"Media",streamMaxHeight:null };
afterEach(() => { chooseSync(a,false); vi.restoreAllMocks(); });
it("does not share positions until opted in and never silently reuses a different sign-in",async () => {
  const list=vi.spyOn(backend,"remoteServers").mockResolvedValue([a]);
  const sync=vi.spyOn(backend,"syncCatalogue").mockResolvedValue({changed:1, conflicts:[]});
  await syncNow();
  expect(list).not.toHaveBeenCalled();
  chooseSync(a,true);
  expect(await syncNow()).toEqual({changed:1, conflicts:[]});
  for(const changed of [{username:"Bea"},{createdAt:2},{url:"https://other.test"},{id:2}]) {
    const b={...a,...changed};
    expect(enabledFor(b)).toBe(false);
    list.mockResolvedValue([b]);
    await syncNow();
  }
  expect(sync).toHaveBeenCalledTimes(1);
  expect(sync).toHaveBeenCalledWith(1);
});

it("queues a paused position behind a slow exchange and drops decisions after logout", async () => {
  chooseSync(a, true);
  vi.spyOn(backend, "remoteServers").mockResolvedValue([a]);
  let finish!: () => void;
  const waiting = new Promise<void>(resolve => { finish = resolve; });
  const sync = vi.spyOn(backend, "syncCatalogue").mockImplementation(async () => {
    await waiting;
    return { changed: 0, conflicts: [] };
  });
  const first = syncNow();
  const pause = syncNow();
  await vi.waitFor(() => expect(sync).toHaveBeenCalledTimes(1));
  finish();
  await Promise.all([first, pause]);
  expect(sync).toHaveBeenCalledTimes(2);
  const point = {location:"tt1234567", updatedAt:50, completed:false, positionMs:2000, durationMs:null};
  const choice = syncNow({conflict:{local:point, remote:point}, keep_local:true});
  chooseSync(a, false);
  await choice;
  expect(sync).toHaveBeenCalledTimes(2);
});

it("retries an offline pause on reconnect and stops listening on unmount", async () => {
  chooseSync(a, true);
  vi.spyOn(bridge, "inTauri").mockReturnValue(true);
  vi.spyOn(backend, "remoteServers").mockResolvedValue([a]);
  const sync = vi.spyOn(backend, "syncCatalogue").mockResolvedValue({changed: 0, conflicts: []});
  vi.spyOn(backend, "catalogueChanges").mockRejectedValue(new Error("legacy"));
  const { unmount } = renderHook(useCatalogueSync);
  await vi.waitFor(() => expect(sync).toHaveBeenCalledTimes(1));
  sync.mockRejectedValueOnce(new Error("offline"));
  const location = "kinora-stream://v1/org.kinora.open-streams/movie/tt1234567";
  emit("player://paused-checkpoint", location);
  await vi.waitFor(() => expect(sync).toHaveBeenCalledTimes(2));
  window.dispatchEvent(new Event("online"));
  await vi.waitFor(() => expect(sync).toHaveBeenCalledTimes(3));
  unmount();
  await Promise.resolve();
  emit("player://paused-checkpoint", location);
  window.dispatchEvent(new Event("online"));
  await syncNow();
  expect(sync).toHaveBeenCalledTimes(4);
});

it("wakes a connected profile once per committed revision and ignores stale notifications", async () => {
  chooseSync(a, true);
  vi.spyOn(bridge, "inTauri").mockReturnValue(true);
  vi.spyOn(backend, "remoteServers").mockResolvedValue([a]);
  const sync = vi.spyOn(backend,"syncCatalogue").mockResolvedValue({changed:1, conflicts:[]});
  let finish!: (n: number) => void;
  const wait = vi.spyOn(backend,"catalogueChanges").mockResolvedValueOnce(4)
    .mockResolvedValueOnce(4).mockResolvedValueOnce(5)
    .mockImplementation(() => new Promise(resolve => { finish = resolve; }));
  const { unmount } = renderHook(useCatalogueSync);
  await vi.waitFor(() => expect(wait).toHaveBeenLastCalledWith(1,5));
  expect(sync).toHaveBeenCalledTimes(2);
  unmount();
  finish(6);
  await syncNow();
  expect(sync).toHaveBeenCalledTimes(3);
});

it("uploads changes to an opted-in profile without waiting a minute", async () => {
  chooseSync(a, true);
  chooseProfile(a, true);
  vi.spyOn(bridge, "inTauri").mockReturnValue(true);
  vi.spyOn(backend, "remoteServers").mockResolvedValue([a]);
  vi.spyOn(backend, "profileEntries").mockResolvedValue([]);
  vi.spyOn(backend, "catalogueChanges").mockResolvedValueOnce(1).mockImplementation(() => new Promise(() => {}));
  const sync = vi.spyOn(backend, "syncProfile").mockResolvedValue({changed: 0, conflicts: []});
  const { unmount } = renderHook(useCatalogueSync);
  await vi.waitFor(() => expect(sync).toHaveBeenCalledOnce());
  window.dispatchEvent(new Event("kinora-profile-saved"));
  window.dispatchEvent(new Event("kinora-profile-saved"));
  await vi.waitFor(() => expect(sync).toHaveBeenCalledTimes(2));
  emit("player://stream-progress", "kinora-stream://v1/demo/series/123/1/1");
  await vi.waitFor(() => expect(sync).toHaveBeenCalledTimes(3));
  unmount();
});
