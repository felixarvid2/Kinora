import { afterEach, expect, it, vi } from "vitest";
import { backend } from "./backend";
import { collect, fileFacts, grouped, match, rememberSources, type Version } from "./discover";
import type { FileDetail, ItemDetail, RemoteServer, StreamRecord } from "@/types/api";
import type { AddonStream } from "./openStreams";

afterEach(() => {vi.restoreAllMocks();localStorage.clear();});
const file = {id:11, path:"/media/movie.mkv",height:1080,durationMs:2600000,streams:[
  {kind:"video",codec:"h264",frameRate:24,width:1920,height:1080},
  {kind:"audio",codec:"aac",language:"eng"},
  {kind:"subtitle",language:"swe"},
],subtitles:[]} as unknown as FileDetail;
const formats = {"video/avc":1080};
it("separates speech, subtitles, unknown data and exact running time", () => {
  const facts = fileFacts(file);
  expect(match(facts,["spoken"],null)).toBe("no");
  const commentary = {kind:"audio",title:"Kommentarspår",language:"sv"} as StreamRecord;
  expect(match(fileFacts({...file,streams:[...file.streams,commentary]}),["spoken"],null)).toBe("no");
  expect(match(facts,["text","short","tv"],formats)).toBe("yes");
  expect(match({text:["sv"]},["spoken"],null)).toBe("unknown");
  expect(match({audio:[null,"eng"]},["spoken"],null)).toBe("unknown");
  expect(match({audio:["sv-SE"]},["spoken"],null)).toBe("yes");
  expect(match({ms:2700000},["short"],null)).toBe("no");
  expect(match(facts,["tv"],null)).toBe("unknown");
  expect(match(facts,["tv"],{"video/avc":720})).toBe("no");
  expect(match({...facts,video:{...facts.video,hdr:"hdr10"} as StreamRecord},["tv"],formats)).toBe("no");
});
it("puts verified audio before uncertain versions without mutating the source order", () => {
  const unknown = {key:"same",text:["sv"]} as Version;
  const verified = {key:"same",audio:["swe"]} as Version;
  const rows = [unknown,verified];
  expect(grouped(rows,["spoken"],null)[0]?.versions).toEqual([verified,unknown]);
  expect(rows).toEqual([unknown,verified]);
});

it("never satisfies a filter across different files of one title", () => {
  const rows = [{key:"same",audio:["sv"],text:[]},{key:"same",audio:["en"],text:["sv"]}] as Version[];
  expect(grouped(rows,["spoken","text"],null)).toEqual([]);
  expect(grouped(rows,["spoken"],null)[0]?.versions).toEqual([rows[0]]);
});
it("groups the same IMDb movie across local, server and Streams without storing URLs", async () => {
  const movie = {id:1,title:"Test",kind:"movie",files:[file],externalIds:[{provider:"imdb",externalId:"tt1234567"}]} as ItemDetail;
  const server = {id:2,name:"Server",streamMaxHeight:null} as RemoteServer;
  vi.spyOn(backend,"listItems").mockResolvedValue([movie]);
  vi.spyOn(backend,"itemDetail").mockResolvedValue(movie);
  vi.spyOn(backend,"remoteServers").mockResolvedValue([server]);
  vi.spyOn(backend,"remoteItems").mockResolvedValue({server,items:[movie],total:1});
  vi.spyOn(backend,"remoteItem").mockResolvedValue(movie);
  vi.spyOn(backend,"downloads").mockResolvedValue([]);
  vi.spyOn(backend,"savedStreams").mockResolvedValue([]);
  vi.spyOn(backend,"streamTitles").mockResolvedValue([]);
  vi.spyOn(backend,"streamActivity").mockResolvedValue({catalogue:[],playback:[]});
  rememberSources("kinora-stream://v1/demo/movie/tt1234567","Test",[
    {url:"https://private.test",kind:"direct",audioLanguages:["sv"]} as AddonStream]);
  expect(JSON.stringify(localStorage)).not.toContain("private.test");
  const {rows} = await collect("Test",24,new AbortController().signal);
  expect(grouped(rows,[],null)[0]?.versions.map(v=>v.source.kind).sort()).toEqual(["local","server","streams"]);
  expect(grouped(rows,["spoken"],null)[0]?.versions.map(v=>v.source.kind)).toEqual(["streams"]);
  const episode = {...movie,kind:"episode" as const,seasonNumber:1,episodeNumber:3,
    ancestors:[{id:7,kind:"show" as const,title:"Test"}]};
  vi.mocked(backend.itemDetail).mockImplementation(async id => id === 7 ? movie : episode);
  vi.mocked(backend.remoteItem).mockImplementation(async (_,id) => id === 7 ? movie : episode);
  rememberSources("kinora-stream://v1/demo/series/tt1234567/1/3","Test",[]);
  const page = await collect("Test",24,new AbortController().signal);
  const group = grouped(page.rows,[],null).find(g => g.key === "episode:tt1234567:1:3");
  expect(group?.versions.map(v=>v.source.kind).sort()).toEqual(["local","server","streams"]);
});
