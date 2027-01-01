import { afterEach, expect, it, vi } from "vitest";
import type { Download, PlaybackSnapshot } from "@/types/api";
import { backend } from "./backend";
import { offlineTracks, saveOfflineTracks } from "./offlineEpisodes";
import { useSyncStatus } from "./catalogueSync";
import { changePlan, inspectCopy, plans, refill, type Plan } from "./travel";
import * as plugin from "./streamPlugin";

const provider = "org.kinora.open-streams";
const root = "kinora-stream://v1/" + provider + "/series/tt1234567/1/";
const tracks = { subtitle:{language:"sv",forced:false,sdh:false} };
const plan:Plan = {location:root+1,title:"Test",count:3,kind:"direct",quality:"720p",tracks};

afterEach(() => {
  vi.restoreAllMocks();
  localStorage.clear();
  useSyncStatus.setState({conflicts:[]});
});

function setup() {
  const copies:Download[] = [];
  const videos = [1,2,3,4,5,6].map(episode => ({season:1,episode,title:"Test",id:String(episode)}));
  const streams = vi.fn(async (_:string,id:string) => {
    const url = "https://example.test/Test.S01E0" + id + ".720p.mkv";
    return {streams:[{url:url+"?token=private"},{url:url.replace("E0"+id,"E09")},{url}]};
  });
  vi.spyOn(plugin,"loadStreamPlugin").mockResolvedValue({api:{
    manifest:() => ({id:provider}), streams,
    meta:async () => ({meta:{id:"tt1234567",name:"Test",videos}}),
  }} as unknown as plugin.LoadedStreamPlugin);
  vi.spyOn(backend,"downloads").mockResolvedValue(copies);
  vi.spyOn(backend,"streamProgress").mockResolvedValue([]);
  const add = vi.spyOn(backend,"downloadStream").mockImplementation(async (s,_,travel) => {
    const copy = {id:copies.length+1,streamLocation:s.location,status:"queued",travel} as Download;
    copies.push(copy);
    return copy;
  });
  return {copies,add,streams};
}

it("reopens a saved plan, skips signed links and other episodes and refills only once",async () => {
  const {copies,add} = setup();
  changePlan(plan.location,plan);
  expect(await refill(plans()[0]!)).toBe(3);
  expect(copies.map(c => c.streamLocation)).toEqual([root+2,root+3,root+4]);
  for (const [s,url,auto] of add.mock.calls) {
    expect(auto).toBe(true);
    expect(url).toBe("https://example.test/Test.S01E0"+s.location.slice(-1)+".720p.mkv");
  }
  expect(offlineTracks(2,root+3)).toEqual(tracks);
  expect(await refill(plan)).toBe(0);
  vi.mocked(backend.streamProgress).mockResolvedValue([{location:root+2,watched:true,positionMs:0,durationMs:null}]);
  expect(await refill(plan)).toBe(1);
  expect(copies[3]?.streamLocation).toBe(root+5);
  expect(JSON.stringify(localStorage)).not.toContain("private");
  changePlan(root+3);
  expect(plans()).toEqual([]);
});

it("respects manual copies, interrupted downloads and an unresolved remote viewing conflict",async () => {
  const {copies,streams} = setup();
  copies.push({id:9,status:"done",streamLocation:root+2} as Download,{id:10,status:"paused",travel:true,streamLocation:root+3} as Download);
  const local = {location:root+4,positionMs:5,durationMs:100,completed:false,updatedAt:23};
  useSyncStatus.setState({conflicts:[{local,remote:{...local,positionMs:55}}]});
  expect(await refill(plan)).toBe(0);
  expect(streams).not.toHaveBeenCalled();
  useSyncStatus.setState({conflicts:[]});
  expect(await refill(plan)).toBe(1);
  expect(offlineTracks(9,root+2)).toBeUndefined();
  expect(streams).toHaveBeenCalledExactlyOnceWith("series","4");
});

it("requires the chosen subtitle to be selected by the local decoder",async () => {
  const d = {id:9,streamLocation:root+2} as Download;
  saveOfflineTracks(d.id,root+2,tracks);
  const s = {hasVideo:true,subtitleTrack:2,tracks:[{id:2,kind:"subtitle",language:"swe",forced:false}]} as PlaybackSnapshot;
  const check = vi.spyOn(backend,"travelCheck").mockResolvedValue(s);
  expect((await inspectCopy(d)).status).toBe("ready");
  check.mockResolvedValue({...s,subtitleTrack:null});
  expect((await inspectCopy(d)).status).toBe("text");
  check.mockResolvedValue(null);
  expect((await inspectCopy(d)).status).toBe("video");
});
