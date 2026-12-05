import { useEffect, useMemo, useState } from "react";
import { useNavigate, useSearchParams } from "react-router";
import { ArrowDownWideNarrow, ArrowUpNarrowWide, Clapperboard, Eye, FolderPlus, Heart, LoaderCircle, Monitor, Music, RefreshCw, Search, Tv } from "lucide-react";
import { Button, Chip, EmptyState, IconButton, PageHeader, Segmented, Select } from "@/components/ui";
import { MediaGrid } from "@/components/Media";
import { backend } from "@/services/backend";
import type { ItemKind, ItemQuery, ItemSort, ItemSummary, LibraryKind } from "@/types/api";
import { useLibraries } from "@/stores/libraries";
import { useScans } from "@/stores/scans";
import { usePlayItem } from "@/hooks/usePlayItem";

export type LibrarySection = "movies" | "tv" | "music";

interface View {
  value: string;
  label: string;
  kinds: ItemKind[];
}

const META: Record<LibrarySection, { title: string; icon: typeof Tv; libraryKinds: LibraryKind[]; noun: string; views: View[] }> = {
  movies: {
    title: "Movies",
    icon: Clapperboard,
    libraryKinds: ["movies", "home_videos", "other"],
    noun: "movie",
    views: [{ value: "all", label: "All", kinds: ["movie", "video"] }],
  },
  tv: { title: "TV Shows", icon: Tv, libraryKinds: ["tv", "anime"], noun: "TV", views: [{ value: "shows", label: "Shows", kinds: ["show"] }] },
  music: {
    title: "Music",
    icon: Music,
    libraryKinds: ["music"],
    noun: "music",
    views: [
      { value: "albums", label: "Albums", kinds: ["album"] },
      { value: "artists", label: "Artists", kinds: ["artist"] },
      { value: "tracks", label: "Tracks", kinds: ["track"] },
    ],
  },
};

const SORTS: { value: ItemSort; label: string }[] = [
  { value: "title", label: "Title" },
  { value: "added", label: "Date added" },
  { value: "year", label: "Year" },
  { value: "rating", label: "Rating" },
  { value: "last_played", label: "Last played" },
];

/** Sorting that reads naturally without flipping the direction. */
const DESCENDING_BY_DEFAULT: ItemSort[] = ["added", "year", "rating", "last_played"];

function useDebounced<T>(value: T, ms: number): T {
  const [v, setV] = useState(value);
  useEffect(() => {
    const t = setTimeout(() => setV(value), ms);
    return () => clearTimeout(t);
  }, [value, ms]);
  return v;
}

export function LibraryPage({ section }: { section: LibrarySection }) {
  const meta = META[section];
  const all = useLibraries((l) => l.libraries);
  const loaded = useLibraries((l) => l.loaded);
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
    let stale = false;
    const ids = libraryId === "all" ? libraries.map((l) => l.id) : [libraryId];
    const query: ItemQuery = {
      kinds,
      sort,
      descending,
      unwatchedOnly: unwatched || undefined,
      favoritesOnly: favorites || undefined,
      minHeight: uhd ? 2000 : undefined,
      genre: genre || undefined,
      search: debounced || undefined,
      limit: 2000,
    };
    void Promise.all(ids.map((id) => backend.listItems({ ...query, libraryId: id })))
      .then((lists) => {
        if (stale) return;
        // Results from several libraries are merged client-side; a single query keeps server order.
        const merged = lists.flat();
        if (lists.length > 1) merged.sort((a, b) => compare(a, b, sort, descending));
        setItems(merged);
      })
      .catch(() => !stale && setItems([]));
    return () => {
      stale = true;
    };
    // `kinds` is derived from `view`.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [libraries, libraryId, view, sort, descending, unwatched, favorites, uhd, genre, debounced, revision]);

  if (loaded && libraries.length === 0) {
    return (
      <>
        <PageHeader title={meta.title} />
        <EmptyState
          icon={meta.icon}
          title={`No ${meta.noun} library yet`}
          action={<Button variant="primary" icon={FolderPlus} onClick={() => navigate("/settings/libraries")}>Add a library</Button>}
        >
          Add a folder with your {meta.noun} files and Kinora will organise it.
        </EmptyState>
      </>
    );
  }

  const filtered = unwatched || favorites || uhd || debounced || genre;
  const isVideo = section !== "music";

  return (
    <>
      <PageHeader
        title={meta.title}
        subtitle={items ? `${items.length} ${items.length === 1 ? "item" : "items"}${scanning ? " · scanning…" : ""}` : undefined}
        actions={
          <>
            {libraries.length > 1 && (
              <Select
                label="Library"
                value={String(libraryId)}
                onChange={(v) => setLibraryId(v === "all" ? "all" : Number(v))}
                options={[{ value: "all", label: "All libraries" }, ...libraries.map((l) => ({ value: String(l.id), label: l.name }))]}
              />
            )}
            <Button
              icon={scanning ? LoaderCircle : RefreshCw}
              disabled={scanning}
              className={scanning ? "[&>svg]:animate-spin" : undefined}
              onClick={() => libraries.forEach((l) => (libraryId === "all" || libraryId === l.id) && void useScans.getState().scan(l.id))}
            >
              {scanning ? "Scanning" : "Scan"}
            </Button>
          </>
        }
      />

      <div className="mb-7 flex flex-wrap items-center gap-3">
        {meta.views.length > 1 && <Segmented label="View" value={view} onChange={setView} options={meta.views} />}
        <label className="relative">
          <Search size={15} className="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-faint" aria-hidden />
          <input
            type="search"
            aria-label={`Search ${meta.title}`}
            placeholder="Search"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            className="h-9 w-56 rounded-lg border border-line bg-surface-2 pr-3 pl-9 text-sm outline-none placeholder:text-faint focus:border-accent"
          />
        </label>
        <div className="flex items-center gap-1">
          <Select
            label="Sort by"
            value={sort}
            onChange={(v) => {
              setSort(v);
              setDescending(DESCENDING_BY_DEFAULT.includes(v));
            }}
            options={SORTS}
          />
          <IconButton
            icon={descending ? ArrowDownWideNarrow : ArrowUpNarrowWide}
            label={descending ? "Descending" : "Ascending"}
            onClick={() => setDescending((d) => !d)}
          />
        </div>
        {(genres.length > 0 || genre) && (
          <Select
            label="Genre"
            value={genre}
            onChange={setGenre}
            options={[{ value: "", label: "All genres" }, ...(genres.includes(genre) || !genre ? genres : [genre, ...genres]).map((g) => ({ value: g, label: g }))]}
          />
        )}
        <div className="flex flex-wrap gap-2">
          {isVideo && <Chip icon={Eye} active={unwatched} onClick={() => setUnwatched((v) => !v)}>Unwatched</Chip>}
          <Chip icon={Heart} active={favorites} onClick={() => setFavorites((v) => !v)}>Favourites</Chip>
          {isVideo && <Chip icon={Monitor} active={uhd} onClick={() => setUhd((v) => !v)}>4K</Chip>}
        </div>
      </div>

      {items === null ? (
        <SkeletonGrid />
      ) : items.length === 0 ? (
        filtered ? (
          <EmptyState icon={Search} title="Nothing matches">Try a different search or turn off some filters.</EmptyState>
        ) : scanning ? (
          <EmptyState icon={LoaderCircle} title="Scanning your folders">Items appear here as soon as the scan finishes.</EmptyState>
        ) : (
          <EmptyState icon={meta.icon} title="This library is empty" action={<Button onClick={() => navigate("/settings/libraries")}>Manage folders</Button>}>
            No playable files were found in its folders.
          </EmptyState>
        )
      ) : (
        <MediaGrid items={items} onPlay={kinds.some((k) => ["movie", "video", "track"].includes(k)) ? (i) => void play(i) : undefined} />
      )}
    </>
  );
}

function compare(a: ItemSummary, b: ItemSummary, sort: ItemSort, descending: boolean): number {
  const key = (i: ItemSummary): string | number =>
    sort === "added" ? i.addedAt : sort === "year" ? (i.year ?? 0) : sort === "rating" ? (i.rating ?? 0) : i.title.toLowerCase();
  const r = key(a) < key(b) ? -1 : key(a) > key(b) ? 1 : 0;
  return descending ? -r : r;
}

function SkeletonGrid() {
  return (
    <div className="grid grid-cols-[repeat(auto-fill,minmax(150px,1fr))] gap-x-5 gap-y-7" aria-hidden>
      {Array.from({ length: 12 }, (_, i) => (
        <div key={i}>
          <div className="aspect-[2/3] animate-pulse rounded-xl bg-surface-2" />
          <div className="mt-2.5 h-3 w-3/4 animate-pulse rounded bg-surface-2" />
        </div>
      ))}
    </div>
  );
}
