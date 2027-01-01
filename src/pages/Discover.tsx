import { useEffect, useRef, useState } from "react";
import { useLocation, useNavigate, useSearchParams } from "react-router";
import { BrowseSearch } from "@/components/BrowseSearch";
import { Dialog } from "@/components/Dialog";
import { Button, Chip, PageHeader, ErrorState } from "@/components/ui";
import { useStreamSearch } from "@/hooks/useStreamSearch";
import { t } from "@/i18n";
import { isAndroid, isTv } from "@/lib/device";
import { formatTime, languageName } from "@/lib/format";
import { profileKey } from "@/lib/profile";
import { artUrl, backend } from "@/services/backend";
import { collect, filters, grouped, match, streamKey, type Filter, type Formats, type Version } from "@/services/discover";
import { parseStreamLocation, streamLocation } from "@/services/streamResume";
import { isActive, playDownloaded, usePlayer } from "@/stores/player";
import { toast } from "@/stores/toasts";

const presets = profileKey("kinora.discover.filters");
function savedFilters(): Filter[][] {
  try {
    const saved: Filter[][] = JSON.parse(localStorage.getItem(presets) || "[]");
    return saved.filter(p => Array.isArray(p) && p.length && p.every(f => filters.includes(f)));
  } catch { return []; }
}

function sourceName(v: Version) {
  switch (v.source.kind) {
    case "server": return v.source.server.name;
    case "streams": return t("Streams");
    case "download": return t("Downloads");
    case "local": return t("Library");
  }
}

function details(v:Version) {
  const names = (codes?: (string|null)[]) => [...new Set(codes?.map(c => c ? languageName(c) : t("Unknown language")))].join(", ") || (codes ? "—" : "?");
  return [v.height && v.height + "p", v.ms && formatTime(v.ms/1000),
    t("Audio") + " · " + names(v.audio), t("Subtitles") + " · " + names(v.text)].filter(Boolean).join("   /   ");
}

const pageSize = 24;
type Result = Awaited<ReturnType<typeof collect>> & {q:string};
type View = {q:string; active:Filter[]; limit:number; key:string; offset:number};
const positions = new Map<string, View>();

export function DiscoverPage() {
  const {key} = useLocation();
  const [params] = useSearchParams();
  const navigate = useNavigate();
  const restore = useRef(positions.get(key));
  const [query, setQuery] = useState(restore.current?.q ?? params.get("q") ?? "");
  const [q, setQ] = useState(query.trim());
  const [limit, setLimit] = useState(restore.current?.limit ?? pageSize);
  const [saved, setSaved] = useState(savedFilters);
  const [active, setActive] = useState<Filter[]>(restore.current?.active ?? []);
  const [formats,setFormats] = useState<Formats>();
  const firstVersion = useRef<HTMLButtonElement>(null);
  const opener = useRef<HTMLButtonElement>(null);
  const [retry, setRetry] = useState(0);
  const [partial,setPartial] = useState<Version[]>([]);
  const [result,setResult] = useState<Result>();
  // Freeze the open picker. A late server response must not shift the
  // version under the remote while the viewer is deciding.
  const [current,setCurrent] = useState<ReturnType<typeof grouped>[number]>();
  useEffect(() => {
    if (current && isTv()) firstVersion.current?.focus({preventScroll:true});
  }, [current]);
  const [busy,setBusy] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const live = useStreamSearch(navigator.onLine ? q : "");
  const labels = {spoken:t("Swedish audio"),text:t("Swedish subtitles"),short:t("Under 45 minutes"),
    offline:t("Available offline"),tv:t("Works on my TV")};
  const tv = active.includes("tv");
  useEffect(() => {
    if (!tv || !isTv()) return;
    let active = true;
    setFormats(undefined);
    void backend.tvFormats().catch(() => null).then(value => {
      if (active) setFormats(value);
    });
    return () => {active = false;};
  }, [tv]);
  useEffect(() => {
    const timer = setTimeout(() => setQ(query.trim()),250);
    return () => clearTimeout(timer);
  },[query]);
  useEffect(() => {
    const controller = new AbortController();
    setPartial([]);
    setResult(old => old?.q === q ? old : undefined);
    void collect(q,limit,controller.signal,setPartial).then(data => {
      if (!controller.signal.aborted) setResult({...data,q});
    });
    return () => controller.abort();
  },[q,limit,retry]);

  const rows = [...(result?.rows ?? partial)];
  const known = new Set(rows.flatMap(v => v.source.kind === "streams" ? [v.source.location] : []));
  for (const meta of [...live.movie,...live.series]) {
    const location = streamLocation(live.provider,meta,null);
    if (!known.has(location)) rows.push({key:streamKey(location,meta.imdbId),title:meta.name,
      source:{kind:"streams",location},audio:meta.audioLanguages,overview:meta.description,offline:false});
  }
  const groups = grouped(rows,active,formats ?? null);
  const poster = artUrl(current?.versions.find(v => v.poster)?.poster);
  const overview = current?.versions.find(v => v.overview)?.overview;
  const checkingTv = tv && isTv() && formats === undefined;
  const loading = !result || live.pending > 0 || q !== query.trim() || checkingTv;
  useEffect(() => {
    if (!restore.current) return;
    // Once the user starts moving, never pull focus back on a late reply.
    const cancel = () => {restore.current = undefined;};
    window.addEventListener("keydown", cancel, true);
    window.addEventListener("pointerdown", cancel, true);
    return () => {
      window.removeEventListener("keydown", cancel, true);
      window.removeEventListener("pointerdown", cancel, true);
    };
  }, []);
  useEffect(() => {
    const view = restore.current;
    if (!view || loading) return;
    const frame = requestAnimationFrame(() => {
      if (restore.current !== view) return;
      const card = Array.from(root.current?.querySelectorAll<HTMLButtonElement>("[data-title-key]") ?? [])
        .find(el => el.dataset.titleKey === view.key);
      const main = card?.closest("main");
      if (card && main) {
        card.focus({preventScroll:true});
        main.scrollTop += card.getBoundingClientRect().top - view.offset;
        restore.current = undefined;
      }
    });
    return () => cancelAnimationFrame(frame);
  },[loading,formats,tv,groups.length]);

  const open = async (version:Version) => {
    const source = version.source;
    setBusy(true);
    try {
      if (source.kind === "streams") {
        const id = parseStreamLocation(source.location);
        const title = version.title.split(" · S")[0];
        const state = id?.episode ? {resume:{...id,title,positionMs:0}} :
          {streamTitle:{location:source.location,title,poster:null,year:version.year ?? null}};
        navigate("/streams",{state:{...state,discover:{location:source.location,active,label:version.label}}});
        return;
      }
      const before = usePlayer.getState().snapshot;
      if (source.kind === "download") await playDownloaded(source.copy.id,source.copy.streamLocation);
      else if (source.kind === "local") await backend.playVersion(source.item,source.file,true);
      else await backend.playRemote(source.server.id,[source.item],0,[version.title]);
      // AppLayout already navigates for a newly active Android video. A
      // second push would put the player between Back and the result card.
      const after = usePlayer.getState().snapshot;
      if (isAndroid() && isActive(after) && after.hasVideo &&
          !(isActive(before) && before.hasVideo && before.location === after.location)) return;
      navigate("/player");
    } catch (e) { toast.error((e as Error).message); }
    finally { setBusy(false); }
  };
  const existing = saved.findIndex(p => p.join() === active.join());
  const save = () => {
    const next = existing === -1 ? [...saved,active] : saved.filter((_,i) => i !== existing);
    try { localStorage.setItem(presets,JSON.stringify(next)); setSaved(next); }
    catch (e) { toast.error((e as Error).message); }
  };
  return <div ref={root} aria-busy={loading}>
    <PageHeader title={t("Find something to watch")} subtitle={t("Library, servers, downloads and Streams")} />
    <BrowseSearch label={t("Search")} value={query} onChange={v => {setQuery(v);setLimit(pageSize);}}
      className="mb-4 h-11 w-full px-4" />
    <div className="flex flex-wrap items-center gap-2">
      {filters.map(f => <Chip key={f} active={active.includes(f)}
        onClick={() => setActive(filters.filter(k => (k === f) !== active.includes(k)))}>{labels[f]}</Chip>)}
      {!!active.length && <>
        <Button onClick={save}>{existing < 0 ? t("Save filter") : t("Remove saved filter")}</Button>
        <Button onClick={() => setActive([])}>{t("Clear filters")}</Button>
      </>}
    </div>
    {!!saved.length && <div className="mt-4 flex flex-wrap items-center gap-2 text-sm text-muted">
      {t("Saved filters")}
      {saved.map((p,i) => <Chip key={p.join()} active={existing === i} onClick={() => setActive(p)}>
        {p.map(f => labels[f]).join(" + ")}
      </Chip>)}
    </div>}
    {tv && <p className="mt-3 text-sm text-muted">{checkingTv ? t("Checking…") : formats ? t("Estimated from the TV decoder, display and file metadata.") : t("Open this filter on Android TV to check decoder support.")}</p>}
    {loading && <p className="my-4" role="status">{t("Searching…")}</p>}
    {result?.error ? <ErrorState error={result.error} onRetry={() => setRetry(n => n+1)} /> :
      (result?.failed || live.failed) && <div className="my-4 flex items-center gap-3" role="status">
        {t("Some sources could not be checked.")}
        <Button onClick={() => {setRetry(n => n+1);live.retry();}}>{t("Try again")}</Button>
      </div>}
    {!loading && !groups.length && !result?.error && <section className="my-6">
      <h2 className="font-semibold">{t("No matches")}</h2>
      <p className="text-sm text-muted">{t("Search for a title or remove a filter.")}</p>
    </section>}
    {[true,false].map(yes => {
      const section = groups.filter(g => g.matched === yes);
      if (!section.length) return null;
      return <section key={String(yes)} className="my-6">
        <h2 className="mb-3 text-lg font-semibold">{yes ? t("Matches") : t("Missing information")} · {section.length}</h2>
        <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
          {section.map(g => {
            const v = g.versions[0]!;
            return <button key={g.key} type="button" className="min-w-0 rounded-xl border border-line bg-surface p-4 text-left hover:bg-surface-2"
              data-tv-link={g.key} data-title-key={g.key} onClick={event => {
                if (positions.size >= 24) positions.delete(positions.keys().next().value!);
                positions.set(key,{key:g.key,offset:event.currentTarget.getBoundingClientRect().top,q,active,limit});
                opener.current = event.currentTarget;
                setCurrent(g);
              }}>
              <span className="block truncate font-semibold">{v.title}</span>
              <span className="mt-1 block truncate text-sm text-accent">{[v.year,...new Set(g.versions.map(sourceName))].filter(Boolean).join(" · ")}</span>
              <span className="mt-2 block truncate text-xs text-muted">{details(v)}</span>
            </button>;
          })}
        </div>
      </section>;
    })}
    {result?.more && <Button onClick={() => setLimit(n => n+pageSize)}>{t("Show more")}</Button>}
    {current && <Dialog open title={current.versions[0]!.title} onClose={() => {
      setCurrent(undefined);
      const card = opener.current;
      requestAnimationFrame(() => { if (card?.isConnected) card.focus({preventScroll:true}); });
    }}>
      {(poster || overview) && <div className="mb-4 flex gap-4">
        {poster && <img className="h-32 w-24 rounded-lg object-cover" alt="" src={poster} />}
        {overview && <p className="line-clamp-5 text-sm leading-relaxed text-muted">{overview}</p>}
      </div>}
      <h3 className="mb-3 text-sm text-muted">{t("Choose version and source")}</h3>
      {current.versions.map((v,i) => <button key={i} ref={i === 0 ? firstVersion : undefined}
        disabled={busy} onClick={() => void open(v)}
        className="mb-3 block w-full rounded-xl border border-line bg-surface-2 p-4 text-left focus-visible:border-accent">
        <span className="font-semibold">{v.source.kind === "streams" ? t("Choose a source") : t("Play")} · {sourceName(v)}</span>
        {v.label && <span className="block break-all text-sm">{v.label}</span>}
        <span className="block text-xs text-muted">{details(v)}</span>
        {match(v,active,formats ?? null) === "unknown" && <span className="text-sm text-accent">
          {t("Missing information")} · {active.filter(f => match(v,[f],formats ?? null) === "unknown").map(f => labels[f]).join(", ")}
        </span>}
      </button>)}
    </Dialog>}
  </div>;
}
