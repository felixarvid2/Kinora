import { afterEach, expect, it, vi } from "vitest";
import { backend } from "./backend";
import { chooseSync, enabledFor, syncNow } from "./catalogueSync";
const a = { id:1, username:"Ada",url:"https://kinora.test",createdAt:1, name:"Media",streamMaxHeight:null };
afterEach(() => { chooseSync(a,false); vi.restoreAllMocks(); });
it("does not share positions until opted in and never silently reuses a different sign-in",async () => {
  const list=vi.spyOn(backend,"remoteServers").mockResolvedValue([a]);
  const sync=vi.spyOn(backend,"syncCatalogue").mockResolvedValue(1);
  await syncNow();
  expect(list).not.toHaveBeenCalled();
  chooseSync(a,true);
  expect(await syncNow()).toBe(1);
  for(const changed of [{username:"Bea"},{createdAt:2},{url:"https://other.test"},{id:2}]) {
    const b={...a,...changed};
    expect(enabledFor(b)).toBe(false);
    list.mockResolvedValue([b]);
    await syncNow();
  }
  expect(sync).toHaveBeenCalledTimes(1);
  expect(sync).toHaveBeenCalledWith(1);
});
