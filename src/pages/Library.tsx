import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useNavigate, useSearchParams } from "react-router";
import { ArrowDownWideNarrow, ArrowUpNarrowWide, Clapperboard, Eye, FolderPlus, Heart, LoaderCircle, Monitor, Music, RefreshCw, Search, Tv } from "lucide-react";
import { Button, Chip, EmptyState, ErrorState, IconButton, PageHeader, Segmented, Select } from "@/components/ui";
import { StreamTitles } from "@/components/StreamTitles";
import { SavedStreams } from "@/components/SavedStreams";
import { useLoad } from "@/hooks/useLoad";
import { parseStreamLocation, parseStreamTitle } from "@/services/streamResume";
import { VirtualMediaGrid } from "@/components/Media";
import { backend, on } from "@/services/backend";
import { libraryStreams } from "@/services/streamLibrary";
import { isActive, usePlayer } from "@/stores/player";
import type { ItemKind, ItemQuery, ItemSort, ItemSummary, LibraryKind } from "@/types/api";
import { useLibraries } from "@/stores/libraries";
import { useScans } from "@/stores/scans";
import { toast } from "@/stores/toasts";
import { usePlayItem } from "@/hooks/usePlayItem";
import { msg, t, tn } from "@/i18n";

export type LibrarySection = "movies" | "tv" | "music";

interface View {
  value: string;
  label: string;
  kinds: ItemKind[];
}

interface Meta {
  title: string;
  icon: typeof Tv;
  libraryKinds: LibraryKind[];
  /** Label of the search box. */
  searchLabel: string;
  /** Title and text of the empty state when there is no library of this kind. */
  emptyTitle: string;
  emptyText: string;
  views: View[];
}

const META: Record<LibrarySection, Meta> = {
  movies: {
    title: msg("Movies"),
    icon: Clapperboard,
    libraryKinds: ["movies", "home_videos", "other"],
    searchLabel: msg("Search Movies"),
    emptyTitle: msg("No movie library yet"),
    emptyText: msg("Add a folder with your movie files and Kinora will organise it."),
    views: [{ value: "all", label: msg("All"), kinds: ["movie", "video"] }],
  },
  tv: {
    title: msg("TV Shows"),
    icon: Tv,
    libraryKinds: ["tv", "anime"],
    searchLabel: msg("Search TV Shows"),
    emptyTitle: msg("No TV library yet"),
    emptyText: msg("Add a folder with your TV files and Kinora will organise it."),
    views: [{ value: "shows", label: msg("Shows"), kinds: ["show"] }],
  },
  music: {
    title: msg("Music"),
    icon: Music,
    libraryKinds: ["music"],
    searchLabel: msg("Search Music"),
    emptyTitle: msg("No music library yet"),
    emptyText: msg("Add a folder with your music files and Kinora will organise it."),
    views: [
      { value: "albums", label: msg("Albums"), kinds: ["album"] },
      { value: "artists", label: msg("Artists"), kinds: ["artist"] },
      { value: "tracks", label: msg("Tracks"), kinds: ["track"] },
    ],
  },
};

const SORTS: { value: ItemSort; label: string }[] = [
  { value: "title", label: msg("Title") },
  { value: "added", label: msg("Date added") },
  { value: "year", label: msg("Year") },
  { value: "rating", label: msg("Rating") },
  { value: "last_played", label: msg("Last played") },
];

/** Sorting that reads naturally without flipping the direction. */
const DESCENDING_BY_DEFAULT: ItemSort[] = ["added", "year", "rating", "last_played"];

function useDebounced<T>(value: T, ms: number): T {
  const [v, setV] = useState(value);
  useEffect(() => {
    const timer = setTimeout(() => setV(value), ms);
    return () => clearTimeout(timer);
  }, [value, ms]);
  return v;
}

export function LibraryPage({ section }: { section: LibrarySection }) {
  const meta = META[section];
  const all = useLibraries((l) => l.libraries);
  const loaded = useLibraries((l) => l.loaded);
  const librariesError = useLibraries((l) => l.error);
  const libraries = useMemo(() => all.filter((l) => meta.libraryKinds.includes(l.kind)), [all, meta]);
  const running = useScans((s) => s.running);
  const revision = useScans((s) => s.revision);
  const navigate = useNavigate();
  const play = usePlayItem();

  const [libraryId, setLibraryId] = useState<number | "all">("all");
  const [view, setView] = useState(meta.views[0]!.value);
  const [sort, setSort] = useState<ItemSort>("title");
  const [descending, setDescending] = useState(false);
  const [unwatched, setUnwatched] = useState(false);
  const [favorites, setFavorites] = useState(false);
  const [uhd, setUhd] = useState(false);
  const [search, setSearch] = useState("");
  // ?genre=Drama opens the grid filtered (genre links on item pages).
  const [params, setParams] = useSearchParams();
  const genre = params.get("genre") ?? "";
  const setGenre = (g: string) => setParams(g ? { genre: g } : {}, { replace: true });
  const [genres, setGenres] = useState<string[]>([]);
  const debounced = useDebounced(search.trim(), 200);
  const [items, setItems] = useState<ItemSummary[] | null>(null);
  // Items come in pages; `total` is how many match, `query` the current filter.
  const [total, setTotal] = useState(0);
  const [query, setQuery] = useState<ItemQuery | null>(null);
  const [loadingMore, setLoadingMore] = useState(false);
  const [error, setError] = useState<Error | null>(null);
  const [attempt, setAttempt] = useState(0);
  const generation = useRef(0);

  // Reset per-section state when switching between sections.
  useEffect(() => {
    setView(META[section].views[0]!.value);
    setLibraryId("all");
    setItems(null);
  }, [section]);

  useEffect(() => {
    if (!libraries.length) return;
    const ids = libraryId === "all" ? libraries.map((l) => l.id) : [libraryId];
    void Promise.all(ids.map((id) => backend.genres(id)))
      .then((lists) => setGenres([...new Set(lists.flat())].sort((a, b) => a.localeCompare(b))))
      .catch(() => setGenres([]));
  }, [libraries, libraryId, revision]);

  const kinds = meta.views.find((v) => v.value === view)?.kinds ?? meta.views[0]!.kinds;
  const scanning = libraries.some((l) => running[l.id]);

  useEffect(() => {
    if (!libraries.length) return;
    const run = ++generation.current;
    const ids = libraryId === "all" ? libraries.map((l) => l.id) : [libraryId];
    const q: ItemQuery = {
      kinds,
      libraryIds: ids,
      sort,
      descending,
      unwatchedOnly: unwatched || undefined,
      favoritesOnly: favorites || undefined,
      minHeight: uhd ? 2000 : undefined,
      genre: genre || undefined,
      search: debounced || undefined,
    };
    void Promise.all([backend.listItems({ ...q, limit: PAGE }), backend.countItems(q)])
      .then(([page, count]) => {
        if (run !== generation.current) return;
        setQuery(q);
        setItems(page);
        setTotal(count);
        setError(null);
      })
      .catch((e: Error) => {
        if (run !== generation.current) return;
        setError(e);
      });
    // `kinds` is derived from `view`.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [libraries, libraryId, view, sort, descending, unwatched, favorites, uhd, genre, debounced, revision, attempt]);

  const loadMore = useCallback(() => {
    if (!query || !items || loadingMore || items.length >= total) return;
    const last = items[items.length - 1];
    if (!last) return;
    const run = generation.current;
    setLoadingMore(true);
    // The next page continues after the last film shown, so a deep page
    // costs what the first one does instead of counting every row before it.
    void backend
      .listItems({ ...query, limit: PAGE, afterId: last.id })
      .then((page) => {
        if (run !== generation.current) return;
        // A page shorter than asked means the library changed meanwhile.
        if (page.length < PAGE) setTotal(items.length + page.length);
        setItems([...items, ...page]);
      })
      .catch((e: Error) => toast.error(e.message))
      .finally(() => setLoadingMore(false));
  }, [query, items, loadingMore, total]);

  const saved = useLoad(() => section === "music" ? Promise.resolve([]) : backend.savedStreams(), [section]);
  const playing = usePlayer(({ snapshot }) =>
    isActive(snapshot) && snapshot.position >= 1 && snapshot.location?.startsWith("kinora-stream://v1/") ? snapshot.location : null);
  const titles = useLoad(async () => {
    if (section === "music") return [];
    const [links, activity] = await Promise.all([backend.streamTitles(), backend.streamActivity()]);
    return libraryStreams(links, activity, usePlayer.getState().snapshot);
  }, [section, playing]);
  const reloadTitles = titles.reload;
  useEffect(() => {
    if (section === "music") return;
    const off = on<string>("player://stream-progress", () => void reloadTitles());
    return () => { void off.then((stop) => stop()); };
  }, [section, reloadTitles]);
  const linked = (titles.data ?? []).filter((item) => parseStreamTitle(item.location)?.type === (section === "tv" ? "series" : "movie"));
  const showStreams = libraryId === "all" && !genre && !favorites;
  const matches = (item: { title: string }) => item.title.toLocaleLowerCase().includes(debounced.toLocaleLowerCase());
  const visibleTitles = showStreams && !uhd ? linked.filter((item) =>
    matches(item) && !(unwatched && item.total && item.completed === item.total && !item.resume),
  ) : [];
  const bookmarks = (saved.data ?? []).filter((stream) => {
    const key = parseStreamLocation(stream.location);
    return key && section === (key.episode ? "tv" : "movies");
  });
  const visible = showStreams ? bookmarks.filter((stream) =>
    (!uhd || stream.quality === "4K") && matches(stream),
  ) : [];
  if (sort === "title" || sort === "year") {
    const compare = (a: { title: string; year: number | null }, b: typeof a) =>
      (sort === "title" ? a.title.localeCompare(b.title) : (a.year ?? 0) - (b.year ?? 0)) * (descending ? -1 : 1);
    visible.sort(compare);
    visibleTitles.sort(compare);
  } else if (sort === "added" && !descending) {
    visible.reverse();
    visibleTitles.reverse();
  }
  const visibleCount = visible.length + visibleTitles.length;
  const savedSection = (
    <>
      {titles.error ? <ErrorState error={titles.error} onRetry={titles.reload} /> : <StreamTitles items={visibleTitles} reload={reloadTitles} />}
      {saved.error ? <ErrorState error={saved.error} onRetry={saved.reload} />
        : <SavedStreams items={visible} reload={saved.reload} row={!!libraries.length && !!items?.length} />}
    </>
  );

  if (!loaded && librariesError) {
    return (
      <>
        <PageHeader title={t(meta.title)} />
        <ErrorState error={librariesError} onRetry={() => useLibraries.getState().refresh()} />
      </>
    );
  }

  if (loaded && libraries.length === 0) {
    return (
      <>
        <PageHeader title={t(meta.title)} />
        {saved.error || titles.error || bookmarks.length || linked.length ? savedSection : saved.data === null || titles.data === null ? <SkeletonGrid /> : (
          <EmptyState
            icon={meta.icon}
            title={t(meta.emptyTitle)}
            action={<Button variant="primary" icon={FolderPlus} onClick={() => navigate("/settings/libraries")}>{t("Add a library")}</Button>}
          >
            {t(meta.emptyText)}
          </EmptyState>
        )}
      </>
    );
  }

  const filtered = unwatched || favorites || uhd || debounced || genre;
  const isVideo = section !== "music";

  return (
    <>
      <PageHeader
        title={t(meta.title)}
        subtitle={items ? tn(total + visibleCount, "{n} item", "{n} items") + (scanning ? ` · ${t("scanning…")}` : "") : undefined}
        actions={
          <>
            {libraries.length > 1 && (
              <Select
                label={t("Library")}
                value={String(libraryId)}
                onChange={(v) => setLibraryId(v === "all" ? "all" : Number(v))}
                options={[{ value: "all", label: t("All libraries") }, ...libraries.map((l) => ({ value: String(l.id), label: l.name }))]}
              />
            )}
            <Button
              icon={scanning ? LoaderCircle : RefreshCw}
              disabled={scanning}
              className={scanning ? "[&>svg]:animate-spin" : undefined}
              onClick={() => libraries.forEach((l) => (libraryId === "all" || libraryId === l.id) && void useScans.getState().scan(l.id))}
            >
              {scanning ? t("Scanning") : t("Scan")}
            </Button>
          </>
        }
      />

      <div className="mb-7 flex flex-wrap items-center gap-3 phone:mb-5 phone:gap-2">
        {meta.views.length > 1 && <Segmented label={t("View")} value={view} onChange={setView} options={meta.views.map((v) => ({ ...v, label: t(v.label) }))} />}
        {/* A phone has the search at the top of the page. */}
        <label className="relative phone:hidden">
          <Search size={15} className="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-faint" aria-hidden />
          <input
            type="search"
            aria-label={t(meta.searchLabel)}
            placeholder={t("Search")}
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            className="h-9 w-56 rounded-lg border border-line bg-surface-2 pr-3 pl-9 text-sm outline-none placeholder:text-faint focus:border-accent"
          />
        </label>
        <div className="flex items-center gap-1">
          <Select
            label={t("Sort by")}
            value={sort}
            onChange={(v) => {
              setSort(v);
              setDescending(DESCENDING_BY_DEFAULT.includes(v));
            }}
            options={SORTS.map((o) => ({ ...o, label: t(o.label) }))}
          />
          <IconButton
            icon={descending ? ArrowDownWideNarrow : ArrowUpNarrowWide}
            label={descending ? t("Descending") : t("Ascending")}
            onClick={() => setDescending((d) => !d)}
          />
        </div>
        {(genres.length > 0 || genre) && (
          <Select
            label={t("Genre")}
            value={genre}
            onChange={setGenre}
            options={[{ value: "", label: t("All genres") }, ...(genres.includes(genre) || !genre ? genres : [genre, ...genres]).map((g) => ({ value: g, label: g }))]}
          />
        )}
        <div className="flex flex-wrap gap-2">
          {isVideo && <Chip icon={Eye} active={unwatched} onClick={() => setUnwatched((v) => !v)}>{t("Unwatched")}</Chip>}
          <Chip icon={Heart} active={favorites} onClick={() => setFavorites((v) => !v)}>{t("Favourites")}</Chip>
          {isVideo && <Chip icon={Monitor} active={uhd} onClick={() => setUhd((v) => !v)}>4K</Chip>}
        </div>
      </div>

      {savedSection}
      {error ? (
        <ErrorState error={error} onRetry={() => setAttempt((n) => n + 1)} />
      ) : items === null ? (
        <SkeletonGrid />
      ) : items.length === 0 ? (
        visibleCount ? null : filtered ? (
          <EmptyState icon={Search} title={t("Nothing matches")}>{t("Try a different search or turn off some filters.")}</EmptyState>
        ) : scanning ? (
          <EmptyState icon={LoaderCircle} title={t("Scanning your folders")}>{t("Items appear here as soon as the scan finishes.")}</EmptyState>
        ) : (
          <EmptyState icon={meta.icon} title={t("This library is empty")} action={<Button onClick={() => navigate("/settings/libraries")}>{t("Manage folders")}</Button>}>
            {t("No playable files were found in its folders.")}
          </EmptyState>
        )
      ) : (
        <>
          <VirtualMediaGrid items={items} onPlay={kinds.some((k) => ["movie", "video", "track"].includes(k)) ? (i) => void play(i) : undefined} />
          {items.length < total && <MorePages shown={items.length} total={total} loading={loadingMore} onMore={loadMore} />}
        </>
      )}
    </>
  );
}

const PAGE = 200;

/** The end of a partly loaded grid: more load as it scrolls into view, or
 *  with the button (keyboard users, or no IntersectionObserver). */
function MorePages({ shown, total, loading, onMore }: { shown: number; total: number; loading: boolean; onMore: () => void }) {
  const marker = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = marker.current;
    if (!el || typeof IntersectionObserver === "undefined") return;
    const seen = new IntersectionObserver((entries) => entries.some((e) => e.isIntersecting) && onMore(), { rootMargin: "800px" });
    seen.observe(el);
    return () => seen.disconnect();
  }, [onMore]);
  return (
    <div ref={marker} className="mt-8 flex flex-col items-center gap-3 text-sm text-muted">
      <span>{t("Showing {n} of {total}", { n: shown, total })}</span>
      <Button onClick={onMore} disabled={loading} icon={loading ? LoaderCircle : undefined}>
        {t("Load more")}
      </Button>
    </div>
  );
}

function SkeletonGrid() {
  return (
    <div className="grid grid-cols-[repeat(auto-fill,minmax(150px,1fr))] gap-x-5 gap-y-7 phone:grid-cols-[repeat(auto-fill,minmax(100px,1fr))] phone:gap-x-3" aria-hidden>
      {Array.from({ length: 12 }, (_, i) => (
        <div key={i}>
          <div className="aspect-[2/3] animate-pulse rounded-xl bg-surface-2" />
          <div className="mt-2.5 h-3 w-3/4 animate-pulse rounded bg-surface-2" />
        </div>
      ))}
    </div>
  );
}
