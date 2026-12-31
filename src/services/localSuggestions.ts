// Use public metadata that Open Streams already fetched. Never send a
// profile's watches, favourites or similarity scores back to a catalogue.
import { profileKey } from "@/lib/profile";
import type { HistoryEntry, StreamActivity, StreamTitle } from "@/types/api";

const CACHE = profileKey("kinora.home.publicTitles.v1");
const PREFIX = "kinora-stream://v1/org.kinora.open-streams/";
const DAY = 86_400_000;
const budget = 160_000;
type Entry = { id:string; type:"movie"|"series"; name:string; year:number|null;
  poster:string|null; genres:string[]; people:string[]; expires:number };
const key = (item:Entry)=>PREFIX+item.type+"/"+item.id;
const watchers = new Set<()=>void>();
let revision=0;
let enabled=false;
let cache: Map<string,Entry> | undefined;
export const suggestionsRevision = () => revision;
export function observeSuggestions(fn:()=>void) {
  watchers.add(fn);
  return ()=>{ watchers.delete(fn); };
}
function changed() {
  revision++;
  for (const fn of watchers) fn();
}

export function enableSuggestions(on:boolean) {
  if (on === enabled && on) return;
  enabled=on;
  if (!on) {
    cache=undefined;
    try { localStorage.removeItem(CACHE); } catch { /* Optional browser storage. */ }
  }
  changed();
}

function tags(raw:unknown) {
  const values = Array.isArray(raw) ? raw : typeof raw === "string" ? raw.split(",") : [];
  return [...new Set(values.slice(0,8).flatMap(v=>
    typeof v === "string" && /^[\p{L}\p{M} .&'-]{2,52}$/u.test(v) ? [v.trim().toLowerCase()] : []))];
}

function safe(raw:unknown, saved:boolean):Entry|null {
  if (!raw || typeof raw!=="object") return null;
  const r = raw as Record<string,unknown>;
  if (typeof r.id!=="string" || !/^tt\d{5,10}$/.test(r.id) || (r.type!=="movie" && r.type!=="series") ||
      typeof r.name!=="string" || !r.name.trim() || r.name.length>160 || /[\\/?=\u0000-\u001f]/.test(r.name)) return null;
  const now=Date.now();
  const expires=saved?Number(r.expires):now+30*DAY;
  if (!Number.isFinite(expires) || expires<=now || expires>now+30*DAY) return null;
  const year=Number(String(r.year??r.releaseInfo??"").match(/\b\d{4}\b/)?.[0])||null;
  if (year && year>new Date(now).getFullYear()) return null;
  const poster=typeof r.poster==="string" && r.poster.length<=220 &&
    /^https:\/\/(?:images\.metahub\.space|image\.tmdb\.org)\/[a-zA-Z0-9._/-]+$/.test(r.poster) ? r.poster : null;
  const people=saved ? tags(r.people) : [...tags(r.director),...tags(r.cast)].slice(0,8);
  return {id:r.id,type:r.type,name:r.name.trim(),year,poster,genres:tags(r.genres),people,expires};
}

function titles() {
  if (cache) return cache;
  cache=new Map();
  try {
    const text=localStorage.getItem(CACHE);
    if (!text || text.length>budget) return cache;
    const saved:unknown=JSON.parse(text);
    if (Array.isArray(saved)) for(const raw of saved.slice(-320)) {
      const row=safe(raw,true);
      if (row) cache.set(key(row),row);
    }
  } catch { /* Bad or expired metadata never blocks Home. */ }
  return cache;
}

export function rememberPublicTitles(values:unknown[]) {
  if (!enabled) return;
  const records=titles();
  let added=false;
  for (const raw of values.slice(0,120)) {
    const entry=safe(raw,false);
    if (!entry) continue;
    const id=key(entry);
    const old=records.get(id);
    if (old) {
      if (!entry.people.length) entry.people=old.people;
      if (!entry.genres.length) entry.genres=old.genres;
      entry.poster??=old.poster;
      entry.year??=old.year;
    }
    records.delete(id);
    records.set(id,entry);
    added=true;
  }
  if (!added) return;
  while (records.size>320) records.delete(records.keys().next().value!);
  for(const [id,entry] of records) if(entry.expires<=Date.now()) records.delete(id);
  let data=JSON.stringify([...records.values()]);
  while(data.length>budget) {
    for(let i=0;i<16 && records.size;i++) records.delete(records.keys().next().value!);
    data=JSON.stringify([...records.values()]);
  }
  try { localStorage.setItem(CACHE,data); } catch { /* Keep the bounded in-memory copy. */ }
  changed();
}

// Ignore search pages, private catalogues and every URL with credentials.
// Parse the extra list away from the render path.
export function rememberPublicPage(url:string, body:string) {
  if (!enabled || body.length>1_500_000 ||
    !/^https:\/\/v3-cinemeta\.strem\.io\/catalog\/(movie|series)\/(top|year)(\/genre=[\w%+-]+)?\.json$/.test(url)) return;
  const read=()=>{
    if (!enabled) return;
    try {
      const raw=JSON.parse(body);
      if(Array.isArray(raw.metas)) rememberPublicTitles(raw.metas);
    } catch { /* Optional catalogue. */ }
  };
  if (typeof requestIdleCallback==="function") requestIdleCallback(read,{timeout:1600});
  else setTimeout(read,0);
}

export function titleWords(text:string) {
  return new Set(text.toLowerCase().normalize("NFC").split(/[^\p{L}\d]+/u)
    .filter(w=>w.length>=4 && !["with","from","that","this","last","first","part","year","eller","från","sista","första"].includes(w)));
}

export function streamSuggestions(activity:StreamActivity,pinned:StreamTitle[], history:HistoryEntry[]=[]): StreamTitle[] {
  if (!enabled) return [];
  const records=titles();
  const used=new Set(pinned.map(p=>p.location));
  const seeds=new Map<string,Entry>();
  // Stream activity covers all finished episodes. Finished films leave
  // Continue Watching, so include those still in the local history.
  const movies=history.filter(h=>h.completed && h.location.startsWith(PREFIX+"movie/"))
    .map(h=>({location:h.location,watched:true,positionMs:0}));
  for (const item of [...movies,...activity.playback]) {
    const id=item.location.replace(/\/\d+\/\d+$/,"");
    used.add(id);
    if (seeds.size===16 || (!item.watched && item.positionMs<120000)) continue;
    const value=records.get(id);
    if (value && value.expires>Date.now()) seeds.set(id,value);
  }
  if (!seeds.size) return [];
  const signals=[...seeds.values()].map(item=>({...item,words:titleWords(item.name)}));
  const scored=[];
  for(const [location,candidate] of records) {
    if (used.has(location) || candidate.expires<=Date.now()) continue;
    const words=titleWords(candidate.name);
    let score=0;
    for(const s of signals) {
      const match = 2*candidate.genres.filter(g=>s.genres.includes(g)).length
        + 4*candidate.people.filter(p=>s.people.includes(p)).length
        + 5*[...words].filter(word=>s.words.has(word)).length;
      if (match) score+=match+Number(s.type===candidate.type)+Number(!!s.year && !!candidate.year && Math.abs(s.year-candidate.year)<5);
    }
    if(score>0) scored.push({location,candidate,score});
  }
  return scored.sort((a,b)=>b.score-a.score || a.location.localeCompare(b.location)).slice(0,12)
    .map(({location,candidate:c})=>({location,title:c.name,poster:c.poster,year:c.year}));
}
