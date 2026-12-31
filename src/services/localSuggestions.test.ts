import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { enableSuggestions, rememberPublicPage, rememberPublicTitles, streamSuggestions } from "./localSuggestions";
import type { StreamActivity } from "@/types/api";

const prefix="kinora-stream://v1/org.kinora.open-streams/series/tt";
const played:StreamActivity={catalogue:[],playback:[{
  location:prefix+"12345/1/1",title:"Air",positionMs:0,durationMs:null,watched:true,
}]};
const film={id:"tt12345",name:"Air",type:"series",year:2019,genres:["Drama"],director:["Jane Doe"]};
const genre={id:"tt12346",name:"Wind",type:"series",year:2018,genres:["Drama"]};
const director={id:"tt12347",name:"Moon",type:"series",year:2019,director:["Jane Doe"]};
const other={id:"tt12348",name:"Day",type:"series",year:2019,genres:["Comedy"]};

beforeEach(()=>{localStorage.clear();enableSuggestions(true);});
afterEach(()=>{enableSuggestions(false);vi.useRealTimers();vi.restoreAllMocks();});

it("ranks shared credits and genres from this profile's watches and excludes saved and started titles",()=>{
  rememberPublicTitles([film,other,genre,director]);
  const network=vi.spyOn(window,"fetch");
  expect(streamSuggestions(played,[]).map(t=>t.title)).toEqual(["Moon","Wind"]);
  expect(streamSuggestions(played,[{title:"Moon",poster:null,year:2019,location:prefix+"12347"}]).map(v=>v.title)).toEqual(["Wind"]);
  expect(streamSuggestions({catalogue:[],playback:[]},[])).toEqual([]);
  expect(streamSuggestions({...played,playback:[{...played.playback[0]!,watched:false,positionMs:100}]},[])).toEqual([]);
  expect(network).not.toHaveBeenCalled();
});

it("ignores private pages, searches, signed posters, playback links and malformed data",async ()=>{
  vi.useFakeTimers();
  rememberPublicTitles([film,{...genre,poster:"https://cdn.invalid/file?secret",url:"https://private.invalid/?key=secret",description:"secret"}]);
  for(const page of ["https://v3-cinemeta.strem.io/catalog/movie/top/search=secret.json","https://private.invalid/catalog/movie/top.json"]) {
    rememberPublicPage(page,JSON.stringify({metas:[director]}));
  }
  await vi.runAllTimersAsync();
  expect(streamSuggestions(played,[]).map(v=>v.title)).toEqual(["Wind"]);
  expect(JSON.stringify(localStorage)).not.toContain("secret");
  enableSuggestions(false);
  rememberPublicTitles([film,genre]);
  expect(localStorage.length).toBe(0);
  expect(streamSuggestions(played,[])).toEqual([]);
});

it("expires public metadata and bounds it during repeated browsing",()=>{
  vi.useFakeTimers();
  for(let i=1;i<=5;i++) {
    rememberPublicTitles(Array.from({length:100},(_,j)=>({...film,id:"tt"+(10000+i*100+j),name:"A".repeat(150)})));
  }
  rememberPublicTitles([film,genre]);
  const raw=localStorage.getItem("kinora.home.publicTitles.v1")!;
  expect(raw.length).toBeLessThanOrEqual(160000);
  expect(JSON.parse(raw).length).toBeLessThanOrEqual(320);
  expect(streamSuggestions(played,[]).length).toBeGreaterThan(0);
  vi.advanceTimersByTime(31*86400*1000);
  expect(streamSuggestions(played,[])).toEqual([]);
});
