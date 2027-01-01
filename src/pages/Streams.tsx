import { PlaybackAdvice } from "@/components/PlaybackHealth";
import { classifyFailure, playTimestamp, type Problem } from "@/services/playbackHealth";
import { useLanguageOptions } from "@/components/SubtitleLanguages";
import { Dialog } from "@/components/Dialog";
// Streams: browse the catalogs of Open Streams, public-domain and openly
// licensed films and series from the Internet Archive, pick an episode and a
// quality, and play over BitTorrent or HTTPS. Open Streams comes with Kinora
// and runs inside it once installed here; an add-on on the network works too.

import { browsePage, browseSources, mergeTitles, type BrowseKind, type BrowseSort, type BrowseSource } from "@/services/streamBrowse";
import { playingTracks, preferences, preferredAudio } from "@/services/seriesTracks";
import { automaticSources, type Choice } from "@/services/automaticSource";
import { playPreferences } from "@/services/playPreferences";
import { consumeQuickPlay } from "@/services/streamLibrary";
import { nextEpisode } from "@/services/streamEpisodes";
import { changePlan, refill } from "@/services/travel";
import { downloadTracks, queueFollowing, saveOfflineTracks } from "@/services/offlineEpisodes";
import { episodeRank, orderedSources, recommendation, savedOrder, saveOrder, type SourceOrder } from "@/services/sourceOrder";
import { useSettings } from "@/stores/settings";
import { QueueToggle } from "@/components/ProfileQueue";
import { VersionPicker } from "@/components/VersionPicker";
import { SaveStreamTitle } from "@/components/StreamTitles";
import { FollowShow, showCount } from "@/components/FollowShow";
import { upcoming } from "@/services/episodeDates";
import { getShow, saveShow } from "@/services/followedShows";
import { streamedEpisodes, streamShow } from "@/services/seriesCalendar";
import { validImage } from "@/services/resumeArtwork";
import { StreamWatch, useStreamProgress } from "@/components/StreamWatch";
import { videoIdFor } from "@/services/stremio";
import { useStremioSources } from "@/hooks/useStremioSources";
import type { StremioAddon } from "@/types/api";
import { useRDPlus } from "@/components/RDPlus";
import { providerName } from "@/services/rdPlus";
import { useDebridConnection, type DebridConnection } from "@/hooks/useDebridConnection";
import { useBack } from "@/lib/back";
import { formatTime } from "@/lib/format";
import { parseStreamTitle, streamLocation, type CloudFailure, type StreamResume } from "@/services/streamResume";
import { useStreamSearch } from "@/hooks/useStreamSearch";
import { StreamSearchResults } from "@/components/StreamSearchResults";
import { MorePages } from "@/components/MorePages";
import { rememberSources, match, type Filter } from "@/services/discover";
import { BrowseSearch } from "@/components/BrowseSearch";
import { StreamGrid } from "@/components/StreamGrid";
import { StreamPoster } from "@/components/StreamPoster";
import { useDownloads } from "@/hooks/useDownloads";
import { useLoad } from "@/hooks/useLoad";
import { isAndroid, isTv } from "@/lib/device";
import { focusOn, onRemote } from "@/lib/remote";
import { isActive, playCatalogueStream, usePlayer } from "@/stores/player";
import { canDownload, cloudSourceKey, permanentSource, sameSource, UnavailableCloudSource, UnavailableSource } from "@/services/savedStreams";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type FormEvent } from "react";
import { useLocation, useNavigate } from "react-router";
import clsx from "clsx";
import {
  ArrowLeft,
  Bookmark,
  BookmarkCheck,
  Cast,
  Check,
  Clock,
  Download,
  ExternalLink,
  Film,
  Flame,
  Link2,
  LoaderCircle,
  Play,
  Plug,
  Popcorn,
  Power,
  RefreshCw,
  Search,
  SlidersHorizontal,
  Sparkles,
  Tv,
  TriangleAlert,
  Wifi,
  WifiOff,
  X,
} from "lucide-react";
import { Button, Card, EmptyState, ErrorState, IconButton, PageHeader, Select, TextInput } from "@/components/ui";
import { TorrentFormatCheck } from "@/components/TorrentFormatCheck";
import { backend } from "@/services/backend";
import {
  ADDON_URL_KEY,
  DEFAULT_ADDON_URL,
  storedAddonUrl,
  episodeCode,
  episodeOrder,
  chromecastSupport,
  withTorrentFile,
  fetchAddonManifest,
  fetchAddonMeta,
  fetchAddonStreams,
  normalizeAddonUrl,
  type AddonManifest,
  type AddonMeta,
  type AddonStream,
  type CatalogMeta,
  type SeriesVideo,
} from "@/services/openStreams";
import { formatBytes } from "@/lib/items";
import { rememberCatalogue, type LibraryStream } from "@/services/streamLibrary";
import type { BundledPlugin, StreamPluginInfo } from "@/types/api";
import { activateStreamPlugin, deactivateStreamPlugin, loadStreamPlugin, type LoadedStreamPlugin } from "@/services/streamPlugin";
import { toast } from "@/stores/toasts";
import { SourceEvidence } from "@/components/SourceEvidence";
import { locale, t, tn } from "@/i18n";

const CHROMECAST = "Chromecast";
const FIXED_QUALITIES = ["4K", "1080p", "720p", "480p"] as const;

function errorText(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

function licenseLabel(url: string | undefined): string {
  const l = (url ?? "").toLowerCase();
  if (l.includes("publicdomain/mark")) return t("Public Domain Mark");
  if (l.includes("publicdomain/zero") || l.includes("cc0")) return t("CC0");
  if (l.includes("licenses/by")) {
    if (l.includes("by-sa")) return "CC BY-SA";
    if (l.includes("by-nc")) return "CC BY-NC";
    if (l.includes("by-nd")) return "CC BY-ND";
    return "CC BY";
  }
  return t("Open licence");
}

function StatusDot({ ok }: { ok: boolean }) {
  return <span aria-hidden className={clsx("inline-block size-2 rounded-full", ok ? "bg-emerald-400" : "bg-danger")} />;
}

/**
 * Open Streams, which comes with the app, when it does not run: installs it,
 * turns it on or says why it did not start.
 */
function BundledPluginCard({
  bundled,
  error,
  busy,
  onStart,
  children,
}: {
  bundled: BundledPlugin;
  error: Error | null;
  busy: boolean;
  onStart: () => void;
  children: React.ReactNode;
}) {
  const { installed, manifest } = bundled;
  const name = manifest.name;
  const off = installed?.status === "disabled";
  const reason = off ? null : (error?.message ?? installed?.error ?? null);
  const failed = !!installed && !off;
  return (
    <Card className="mb-8">
      <div className="flex items-start gap-3">
        <span className={clsx("flex size-10 shrink-0 items-center justify-center rounded-xl", failed ? "bg-danger/15 text-danger" : "bg-accent-soft text-accent")}>
          {failed ? <TriangleAlert size={18} aria-hidden /> : <Plug size={18} aria-hidden />}
        </span>
        <div className="min-w-0">
          <h2 className="font-semibold">
            {failed ? t("{name} could not start", { name }) : off ? t("{name} is turned off", { name }) : t("Install {name}", { name })}
          </h2>
          {reason && (
            <p role="alert" className="mt-1 text-sm leading-relaxed break-words text-danger">
              {reason}
            </p>
          )}
          <p className="mt-1 text-sm leading-relaxed text-muted">
            {t("It comes with Kinora and runs inside the app. No server, computer or terminal is needed.")}
          </p>
          <p className="mt-2 text-xs leading-relaxed text-faint">
            {t("It sends requests to the Internet Archive, torrent sites and the pages you add. With BitTorrent, others who share the same file can see your IP address.")}
          </p>
        </div>
      </div>
      <Button variant="primary" icon={busy ? LoaderCircle : off ? Power : failed ? RefreshCw : Download} disabled={busy} onClick={onStart} className="mt-5 h-10">
        {busy ? t("Starting…") : off ? t("Turn on") : failed ? t("Install again") : t("Install")}
      </Button>
      {children}
    </Card>
  );
}

/** The add-on connection status and its address form. */
function AddonConnection({
  manifest,
  error,
  busy,
  baseUrl,
  draftUrl,
  onDraftChange,
  onConnect,
  onRetry,
  editing,
  setEditing,
  checked,
  plugin,
  bundled,
  pluginError,
  starting,
  onStartPlugin,
}: {
  manifest: AddonManifest | null;
  error: Error | null;
  busy: boolean;
  baseUrl: string;
  draftUrl: string;
  onDraftChange: (value: string) => void;
  onConnect: (e: FormEvent) => void;
  onRetry: () => void;
  editing: boolean;
  setEditing: (editing: boolean) => void;
  /** Whether the plugins have been looked at yet. */
  checked: boolean;
  plugin?: StreamPluginInfo | null;
  bundled: BundledPlugin | null;
  pluginError: Error | null;
  starting: boolean;
  onStartPlugin: () => void;
}) {
  const [ownAddon, setOwnAddon] = useState(() => storedAddonUrl() !== DEFAULT_ADDON_URL);
  const offline = !manifest && !!error;
  // Don't give the TV remote a temporary address field to focus. The
  // keyboard could open and focus would disappear with the form.
  if (busy && !manifest) {
    return (
      <Card className="mb-8">
        <div className="flex items-center gap-3 text-sm text-muted" role="status" aria-busy="true">
          <LoaderCircle size={18} className="animate-spin text-accent" aria-hidden />
          {checked ? t("Looking for the add-on at {url}…", { url: baseUrl }) : t("Loading…")}
        </div>
      </Card>
    );
  }
  if (manifest && plugin) {
    const own = bundled?.installed?.id === plugin.id ? bundled : null;
    const notAllowed = !!own && own.requested.some((p) => !own.installed!.granted.includes(p));
    return (
      <Card className="mb-8 flex flex-wrap items-center justify-between gap-3 py-4">
        <div className="flex min-w-0 items-center gap-3">
          <span className="flex size-9 shrink-0 items-center justify-center rounded-xl bg-accent-soft text-accent">
            <Plug size={17} aria-hidden />
          </span>
          <div className="min-w-0">
            <div className="flex items-center gap-2 text-sm font-semibold">
              <StatusDot ok />
              <span>{manifest.name}</span>
              <span className="font-normal text-faint">{manifest.version}</span>
            </div>
            {notAllowed ? (
              <div className="text-xs text-danger">{t("It may not use the internet, so it finds nothing.")}</div>
            ) : (
              <div className="truncate text-xs text-muted">{t("Running inside Kinora · no server needed")}</div>
            )}
          </div>
        </div>
        {own && (notAllowed || own.newer) && (
          <Button variant="primary" icon={starting ? LoaderCircle : notAllowed ? Wifi : Download} disabled={starting} onClick={onStartPlugin}>
            {notAllowed ? t("Allow internet access") : t("Update to {version}", { version: own.manifest.version })}
          </Button>
        )}
      </Card>
    );
  }
  if (manifest && !editing) {
    return (
      <Card className="mb-8 flex flex-wrap items-center justify-between gap-3 py-4">
        <div className="flex min-w-0 items-center gap-3">
          <span className="flex size-9 shrink-0 items-center justify-center rounded-xl bg-accent-soft text-accent">
            <Plug size={17} aria-hidden />
          </span>
          <div className="min-w-0">
            <div className="flex items-center gap-2 text-sm font-semibold">
              <StatusDot ok />
              <span>{manifest.name}</span>
              <span className="font-normal text-faint">{manifest.version}</span>
            </div>
            <div className="truncate text-xs text-muted">{t("Add-on connected at {url}", { url: baseUrl })}</div>
          </div>
        </div>
        <Button variant="ghost" icon={SlidersHorizontal} onClick={() => setEditing(true)}>
          {t("Change add-on")}
        </Button>
      </Card>
    );
  }

  const form = (
    <>
      {offline ? (
        <div className="flex items-start gap-3">
          <span className="flex size-10 shrink-0 items-center justify-center rounded-xl bg-danger/15 text-danger">
            <WifiOff size={18} aria-hidden />
          </span>
          <div className="min-w-0">
            <h2 className="font-semibold">{t("The add-on is not answering")}</h2>
            <p className="mt-1 text-sm leading-relaxed text-muted">{error.message}</p>
          </div>
        </div>
      ) : manifest ? (
        <div className="flex items-center gap-2 text-sm">
          <StatusDot ok />
          <span className="font-semibold">{manifest.name}</span>
          <span className="text-faint">{manifest.version}</span>
          <span className="min-w-0 truncate text-muted">· {baseUrl}</span>
        </div>
      ) : null}

      {offline && (
        <div className="mt-5 rounded-xl border border-line bg-surface-2/50 p-4 text-sm">
          <div className="font-medium">{t("Start it in a terminal")}</div>
          <pre className="mt-2 overflow-x-auto rounded-lg bg-surface px-3 py-2 font-mono text-xs leading-relaxed text-fg">
            {"cd kinora-plugins/plugins/open-streams\nnpm install\nnpm start"}
          </pre>
          <p className="mt-2 text-xs leading-relaxed text-muted">
            {t("It listens on 127.0.0.1:8787 and talks to the Internet Archive. Keep the terminal open while you watch, then press Try again.")}
          </p>
        </div>
      )}

      <form onSubmit={onConnect} className={clsx("mt-4 flex flex-col gap-2 sm:flex-row", offline && "mt-5")}>
        <div className="relative min-w-0 flex-1">
          <Link2 size={15} className="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-faint" aria-hidden />
          <TextInput
            aria-label={t("Add-on address")}
            value={draftUrl}
            onChange={(e) => onDraftChange(e.target.value)}
            placeholder={DEFAULT_ADDON_URL}
            className="h-10 w-full pl-9 font-mono text-xs"
            spellCheck={false}
          />
        </div>
        <div className="flex gap-2">
          <Button type="submit" variant="primary" icon={busy ? LoaderCircle : manifest ? Wifi : Plug} disabled={busy} className="h-10">
            {busy ? t("Connecting…") : manifest ? t("Connect") : t("Try again")}
          </Button>
          {manifest && (
            <Button
              variant="ghost"
              onClick={() => {
                onDraftChange(baseUrl);
                setEditing(false);
              }}
            >
              {t("Cancel")}
            </Button>
          )}
          {!manifest && error && (
            <Button variant="ghost" icon={RefreshCw} onClick={onRetry} disabled={busy}>
              {t("Retry")}
            </Button>
          )}
        </div>
      </form>
      <p className="mt-2 text-xs text-faint">{t("Loopback and private local-network add-ons are accepted (127.0.0.1, localhost, 10.x, 172.16–31.x, 192.168.x or *.local).")}</p>
    </>
  );
  if (!offline || !bundled || (bundled.installed?.status === "running" && !pluginError)) return <Card className="mb-8">{form}</Card>;
  // The plugin comes first; an add-on of the user's own is a button away.
  return (
    <BundledPluginCard bundled={bundled} error={pluginError} busy={starting} onStart={onStartPlugin}>
      <div className="mt-6 border-t border-line pt-4">
        <Button variant="ghost" icon={Link2} aria-expanded={ownAddon} onClick={() => setOwnAddon((v) => !v)} className="-ml-3">
          {t("Use an add-on on your network instead")}
        </Button>
        {ownAddon && <div className="mt-4">{form}</div>}
      </div>
    </BundledPluginCard>
  );
}

function Pill({ active, onClick, children }: { active: boolean; onClick: () => void; children: React.ReactNode }) {
  return (
    <button
      type="button"
      aria-pressed={active}
      onClick={onClick}
      className={clsx(
        "inline-flex h-8 items-center gap-1.5 rounded-lg px-3 text-sm font-medium transition-colors duration-150 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent",
        active ? "bg-surface-3 text-fg shadow-sm" : "text-muted hover:text-fg",
      )}
    >
      {children}
    </button>
  );
}

function QualityChip({ active, available, onClick, children }: { active: boolean; available: boolean; onClick: () => void; children: React.ReactNode }) {
  return (
    <button
      type="button"
      aria-pressed={active}
      onClick={onClick}
      title={available ? undefined : t("Not available for this title")}
      className={clsx(
        "inline-flex h-8 items-center rounded-full border px-3 text-xs font-semibold transition-colors duration-150 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent",
        active
          ? "border-accent/60 bg-accent-soft text-accent"
          : available
            ? "border-line text-muted hover:border-fg/20 hover:text-fg"
            : "border-dashed border-line text-faint hover:text-muted",
      )}
    >
      {children}
    </button>
  );
}

const NO_ADDONS: StremioAddon[] = [];

export function StreamsPage() {
  const route = useLocation();
  const navigate = useNavigate();
  const linked = route.state?.streamTitle as LibraryStream | undefined;
  const link = linked && parseStreamTitle(linked.location);
  const [resume, setResume] = useState<StreamResume | null>(() => route.state?.resume ?? null);
  const initialSearch = resume?.previous ? resume.title : "";
  const origin = useRef<{ main: HTMLElement; top: number; button: HTMLButtonElement } | null>(null);
  const { connection: debrid } = useDebridConnection();
  // Read the local installation list in parallel with RD. Returning from
  // Settings always picks up newly installed or removed providers.
  const installed = useLoad(() => backend.stremioList(), []);
  const addons = installed.data ?? (installed.error ? NO_ADDONS : undefined);
  const [baseUrl, setBaseUrl] = useState(storedAddonUrl);
  const [draftUrl, setDraftUrl] = useState(baseUrl);
  const [plugin, setPlugin] = useState<LoadedStreamPlugin | null>(null);
  const [pluginChecked, setPluginChecked] = useState(false);
  const [bundled, setBundled] = useState<BundledPlugin | null>(null);
  const [pluginError, setPluginError] = useState<Error | null>(null);
  const [pluginRun, setPluginRun] = useState(0);
  const [starting, setStarting] = useState(false);
  const [editing, setEditing] = useState(false);
  const [manifest, setManifest] = useState<AddonManifest | null>(null);
  const [manifestError, setManifestError] = useState<Error | null>(null);
  const [connecting, setConnecting] = useState(true);
  const [manifestRun, setManifestRun] = useState(0);
  const separate = useSettings((s) => s.settings?.interface.separate_stream_tabs ?? true);
  const [tab, setTab] = useState<Exclude<BrowseKind, "all">>(resume?.episode || link?.type === "series" ? "series" : "movie");
  const kind = separate ? tab : "all";
  const [genre, setGenre] = useState("");
  const [sort, setSort] = useState<BrowseSort>("popular");
  const [customCatalogId, setCustomCatalogId] = useState<string | null>(null);
  const [selected, setSelected] = useState<CatalogMeta | null>(null);
  const [titles, setTitles] = useState<CatalogMeta[]>([]);
  const offsets = useRef<(number | null)[]>([]);
  const [allQuery, setAllQuery] = useState(separate ? "" : initialSearch);
  const [query, setQuery] = useState(separate ? initialSearch : "");
  const [debounced, setDebounced] = useState(separate ? initialSearch : "");
  const [catalogLoading, setCatalogLoading] = useState(false);
  const [catalogError, setCatalogError] = useState<Error | null>(null);
  const [hasMore, setHasMore] = useState(false);
  const catalogRun = useRef(0);
  const request = useRef<AbortController | null>(null);

  const customCatalogs = manifest ? manifest.catalogs.filter((c) => c.id.startsWith("custom-")) : [];
  const activeCustomCatalog = customCatalogId ? (customCatalogs.find((c) => c.id === customCatalogId) ?? null) : null;
  const anime = !activeCustomCatalog && kind === "anime";
  const merged = !activeCustomCatalog && kind === "all";
  const sources = useMemo<BrowseSource[]>(() => {
    if (!manifest) return [];
    if (activeCustomCatalog) return [{ catalog: activeCustomCatalog }];
    return browseSources(manifest, plugin?.info.id, kind, sort);
  }, [manifest, plugin, activeCustomCatalog, kind, sort]);
  const options = sources.filter((s) => !s.animeOnly).map(({ catalog }) => catalog.extra?.find(e => e.name === "genre")?.options ?? []);
  const genres = anime ? [] : (options[0] ?? []).filter((name) => options.every((list) => list.includes(name)));
  const activeGenre = !activeCustomCatalog && genres.includes(genre) ? genre : "";
  // The supplemental anime feeds cannot also filter by another genre.
  const catalogs = useMemo(() => activeGenre ? sources.filter((s) => !s.animeOnly) : sources, [sources, activeGenre]);
  // A text search can silently drop a provider's genre restriction.
  const search = anime ? "" : debounced;
  const metas = anime && debounced
    ? titles.filter((m) => m.name.toLowerCase().includes(debounced.toLowerCase())) : titles;
  const combined = !!manifest && !activeCustomCatalog && !!allQuery.trim();
  const openTitle = (item: CatalogMeta, button: HTMLButtonElement) => {
    const main = button.closest("main");
    if (main) origin.current = { main, top: main.scrollTop, button };
    if (!resume?.previous || item.type !== (resume.episode ? "series" : "movie")) setResume(null);
    setSelected(item);
  };

  const closeDetail = () => {
    if (linked || route.state?.discover) { navigate(-1); return; }
    setSelected(null);
    setResume(null);
  };
  useBack(!!selected, closeDetail);

  // The detail replaces the grid inside the same scrolling <main>.
  useLayoutEffect(() => {
    const saved = origin.current;
    if (!saved) return;
    if (selected) {
      saved.main.scrollTop = 0;
    } else {
      saved.main.scrollTop = saved.top;
      saved.button.focus({ preventScroll: true });
      origin.current = null;
    }
  }, [selected]);

  useEffect(() => {
    if (linked && manifest) {
      const key = parseStreamTitle(linked.location);
      if (key && key.provider === manifest.id) {
        setSelected({ id: key.itemId, type: key.type, name: linked.title, poster: linked.poster ?? undefined,
          releaseInfo: linked.year?.toString() });
      }
    } else if (manifest && resume?.itemId && resume.provider === manifest.id) {
      setSelected({ id: resume.itemId, type: resume.episode ? "series" : "movie", name: resume.title });
    }
  }, [manifest, resume, linked]);

  // An installed stream plugin replaces the HTTP add-on automatically.
  useEffect(() => {
    let live = true;
    void (async () => {
      let loaded: LoadedStreamPlugin | null = null;
      let failed: Error | null = null;
      try {
        loaded = await loadStreamPlugin();
      } catch (e) {
        failed = e instanceof Error ? e : new Error(String(e));
      }
      const offer = await backend.bundledPlugin().catch(() => null);
      if (!live) return;
      setPlugin(loaded);
      setPluginError(failed);
      setBundled(offer);
      const address = loaded ? activateStreamPlugin(loaded) : storedAddonUrl();
      setBaseUrl(address);
      setDraftUrl(address);
      setStarting(false);
      setPluginChecked(true);
      setManifestRun((n) => n + 1);
    })();
    return () => {
      live = false;
      deactivateStreamPlugin();
    };
  }, [pluginRun]);

  /** Install the plugin that comes with the app, or turn it on. */
  const startPlugin = async () => {
    if (!bundled) return;
    setStarting(true);
    try {
      const { installed, manifest: offered } = bundled;
      const now =
        installed?.status === "disabled" && !bundled.newer
          ? await backend.setPluginEnabled(installed.id, true)
          : await backend.installBundledPlugin();
      if (now.status !== "running") throw new Error(now.error ?? t("{name} could not start", { name: offered.name }));
      if (!installed) toast.success(t("{name} installed", { name: now.name }));
      setPluginRun((n) => n + 1);
    } catch (e) {
      setPluginError(e instanceof Error ? e : new Error(String(e)));
      setStarting(false);
    }
  };

  // Fetch the manifest whenever the address changes, the user retries, or the add-on is reconnected.
  useEffect(() => {
    if (!pluginChecked) return;
    const controller = new AbortController();
    setConnecting(true);
    setManifestError(null);
    fetchAddonManifest(baseUrl, controller.signal)
      .then((m) => {
        if (controller.signal.aborted) return;
        setManifest(m);
        setManifestError(null);
      })
      .catch((e) => {
        if (controller.signal.aborted) return;
        setManifest(null);
        setManifestError(e as Error);
      })
      .finally(() => {
        if (!controller.signal.aborted) setConnecting(false);
      });
    return () => controller.abort();
  }, [baseUrl, manifestRun, pluginChecked]);

  // Wait for typing to pause before searching.
  useEffect(() => {
    const timer = setTimeout(() => setDebounced(query.trim()), 180);
    return () => clearTimeout(timer);
  }, [query]);

  const loadCatalog = useCallback(
    async (append = false) => {
      if (!manifest || !catalogs.length) return;
      request.current?.abort();
      const controller = new AbortController();
      request.current = controller;
      const run = ++catalogRun.current;
      setCatalogLoading(true);
      setCatalogError(null);
      if (!append) {
        offsets.current = catalogs.map(() => 0);
        setTitles([]);
        setHasMore(false);
      }
      // Each catalog has its own cursor. An exhausted movie page must not
      // suppress the remaining series or shift the next series offset.
      const pages: CatalogMeta[][] = catalogs.map(() => []);
      const results = await Promise.allSettled(catalogs.map(async (source, index) => {
        const skip = offsets.current[index];
        if (skip == null) return;
        const show = (page: { metas: CatalogMeta[] }) => {
          if (run !== catalogRun.current) return;
          pages[index] = page.metas;
          if (!append) setTitles(mergeTitles(pages, sort));
        };
        const page = await browsePage(baseUrl, manifest, source, { search, skip, genre: activeGenre }, controller.signal, show);
        if (run !== catalogRun.current) return;
        offsets.current[index] = page.next;
        show(page);
      }));
      if (run !== catalogRun.current) return;
      const failed = results.find((result) => result.status === "rejected");
      if (failed) setCatalogError(failed.reason as Error);
      if (append) setTitles((previous) => mergeTitles(pages, sort, previous));
      setHasMore(offsets.current.some((skip) => skip != null && skip > 0));
      setCatalogLoading(false);
    },
    [baseUrl, manifest, catalogs, activeGenre, search, sort],
  );

  // Refresh the catalog when the add-on, tab, sort order or search changes.
  useEffect(() => {
    // A library link opens the detail directly and returns to the library.
    if (manifest && link?.provider !== manifest.id) void loadCatalog();
    return () => {
      request.current?.abort();
      catalogRun.current++;
    };
  }, [manifest, loadCatalog, link?.provider]);

  const resetBrowse = () => {
    catalogRun.current++;
    setTitles([]);
    setCatalogError(null);
    setHasMore(false);
    setCatalogLoading(false);
  };

  const chooseKind = (next: typeof tab) => {
    setAllQuery("");
    if (next === kind) return;
    setResume(null);
    resetBrowse();
    setTab(next);
    setGenre("");
    setSort("popular");
    setCustomCatalogId(null);
    setSelected(null);
    setQuery("");
    setDebounced("");
  };

  const chooseSort = (next: BrowseSort) => {
    if (next === sort) return;
    resetBrowse();
    setCustomCatalogId(null);
    setSort(next);
  };

  const chooseCustomCatalog = (id: string | null) => {
    if (id === customCatalogId) return;
    setAllQuery("");
    setResume(null);
    resetBrowse();
    setSelected(null);
    setQuery("");
    setDebounced("");
    setCustomCatalogId(id);
  };

  // If a page was deleted while it was selected, fall back to the built-in catalogs.
  useEffect(() => {
    if (!customCatalogId || connecting || !manifest) return;
    if (!manifest.catalogs.some((c) => c.id === customCatalogId)) {
      setCustomCatalogId(null);
      resetBrowse();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [manifest, customCatalogId, connecting]);

  const reconnect = () => {
    resetBrowse();
    setSelected(null);
    setCustomCatalogId(null);
    setManifest(null);
    setManifestError(null);
    setManifestRun((n) => n + 1);
  };

  const connect = (e: FormEvent) => {
    e.preventDefault();
    let next: string;
    try {
      next = normalizeAddonUrl(draftUrl);
    } catch (err) {
      toast.error(errorText(err));
      return;
    }
    setEditing(false);
    setSelected(null);
    setQuery("");
    setDebounced("");
    resetBrowse();
    try {
      localStorage.setItem(ADDON_URL_KEY, next);
    } catch {
      // Storage can be unavailable; the address still works for this session.
    }
    if (next === baseUrl) {
      reconnect();
    } else {
      setCustomCatalogId(null);
      setBaseUrl(next);
      setDraftUrl(next);
    }
  };

  const ready = !!manifest && catalogs.length > 0;
  const tabs = [
    { value: "movie", label: t("Movies"), icon: Film },
    { value: "series", label: t("TV Shows"), icon: Tv },
    { value: "anime", label: t("Anime"), icon: Sparkles },
  ] as const;
  const searchLabel = merged ? t("Search movies, TV shows and anime") : t("Search movies and TV shows");
  const tabSearch = activeCustomCatalog ? t("Search this page") : anime ? t("Filter loaded anime") : kind === "series" ? t("Search series") : t("Search films");
  const searching = catalogLoading && !catalogError;

  return (
    <>
      <PageHeader
        title={t("Streams")}
        actions={!selected && <Button onClick={() => navigate("/discover")}>{t("Find something to watch")}</Button>}
        subtitle={t("Public-domain and openly licensed films and series from the Internet Archive, streamed over BitTorrent or HTTPS.")}
      />

      {selected && manifest && (
        <StreamDetail
          key={selected.id}
          baseUrl={baseUrl}
          item={selected}
          pluginId={plugin?.info.id ?? null}
          provider={manifest.id}
          debrid={debrid}
          addons={addons}
          resume={resume}
          fromLibrary={linked}
          fromCalendar={route.state?.calendar === true}
          onBack={closeDetail}
        />
      )}
      {/* Keep the loaded grid mounted so Back restores the scroll position. */}
      <div hidden={!!selected}>
          {link && manifest && link.provider !== manifest.id && (
            <p role="status" className="mb-5 text-sm text-muted">{t("Reconnect the original add-on to open this title.")}</p>
          )}
          {resume && manifest && !selected && (
            <div className="mb-5 flex flex-wrap items-center justify-between gap-3 rounded-xl bg-surface p-4 text-sm" role="status">
              {resume.previous
                ? t("Choose the matching title for {title} to resume at {time}.", {
                  title: resume.episode ? resume.title + " · " + episodeCode(resume.episode.season, resume.episode.episode) : resume.title,
                  time: formatTime(resume.positionMs / 1000),
                })
                : t("Reconnect the original add-on to resume this stream.")}
              <Button variant="ghost" onClick={() => setResume(null)}>{t("Cancel")}</Button>
            </div>
          )}
          <AddonConnection
            manifest={manifest}
            error={manifestError}
            busy={connecting}
            baseUrl={baseUrl}
            draftUrl={draftUrl}
            onDraftChange={setDraftUrl}
            onConnect={connect}
            onRetry={reconnect}
            editing={editing || !manifest}
            setEditing={setEditing}
            checked={pluginChecked}
            plugin={plugin?.info ?? null}
            bundled={bundled}
            pluginError={pluginError}
            starting={starting}
            onStartPlugin={() => void startPlugin()}
          />

          {manifest?.id === "org.kinora.open-streams" && customCatalogs.length > 0 && (
            <div className="mb-5 flex flex-wrap items-center gap-2" role="group" aria-label={t("Pick a catalog")}>
              <Pill active={!activeCustomCatalog} onClick={() => chooseCustomCatalog(null)}>
                {t("Internet Archive")}
              </Pill>
              {customCatalogs.map((catalog) => (
                <Pill key={catalog.id} active={customCatalogId === catalog.id} onClick={() => chooseCustomCatalog(catalog.id)}>
                  {catalog.name}
                </Pill>
              ))}
            </div>
          )}

          {manifest && !activeCustomCatalog && (
            <div className="relative mb-5">
              <Search size={18} className="pointer-events-none absolute top-1/2 left-3.5 -translate-y-1/2 text-accent" aria-hidden />
              <BrowseSearch label={searchLabel} value={allQuery} onChange={setAllQuery}
                onBack={combined && !selected ? () => setAllQuery("") : undefined}
                className="h-12 w-full rounded-xl pl-11 pr-12 [&::-webkit-search-cancel-button]:hidden" />
              {allQuery && <IconButton icon={X} label={t("Clear search")} onClick={() => setAllQuery("")}
                className="absolute top-1/2 right-1.5 -translate-y-1/2" />}
            </div>
          )}

          {manifest && !activeCustomCatalog && (separate || !combined) && (
            <div className="mb-7 flex flex-wrap items-center justify-between gap-3">
              {separate && (
                <div role="tablist" aria-label={t("Browse")} className="inline-flex max-w-full flex-wrap rounded-xl bg-surface-2 p-1">
                  {tabs.map(({ value, label, icon: Icon }) => (
                    <button
                      key={value}
                      type="button"
                      role="tab"
                      aria-selected={!combined && kind === value}
                      onClick={() => chooseKind(value)}
                      className={clsx(
                        "inline-flex h-9 items-center gap-1.5 whitespace-nowrap rounded-lg px-2.5 text-sm font-medium transition-colors focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent sm:px-4 max-sm:px-2",
                        !combined && kind === value ? "bg-surface-3 text-fg shadow-sm" : "text-muted hover:text-fg",
                      )}
                    >
                      <Icon size={15} aria-hidden className="max-sm:hidden" />
                      {label}
                    </button>
                  ))}
                </div>
              )}

              {!combined && genres.length > 0 && (
                <select
                  aria-label={t("Genre")}
                  className="h-11 rounded-xl bg-surface-2 px-4 text-sm text-fg focus-visible:outline-accent"
                  value={activeGenre}
                  onChange={event => { resetBrowse(); setGenre(event.target.value); }}
                >
                  <option value="">{t("All genres")}</option>
                  {genres.map(name => <option key={name} value={name}>{name}</option>)}
                </select>
              )}

              {!combined && !anime && <div role="group" aria-label={t("Sort by")} className="inline-flex rounded-xl bg-surface-2 p-1">
                <Pill active={sort === "popular"} onClick={() => chooseSort("popular")}>
                  <Flame size={14} aria-hidden />
                  {t("Popular")}
                </Pill>
                <Pill active={sort === "newest"} onClick={() => chooseSort("newest")}>
                  <Sparkles size={14} aria-hidden />
                  {t("Newest")}
                </Pill>
              </div>}
            </div>
          )}

          {combined && (
            <CombinedSearch query={allQuery.trim()} baseUrl={baseUrl} manifest={manifest} onOpen={openTitle}
              mixedTitles={merged ? titles : undefined} />
          )}

          {!combined && manifest && !ready && !connecting && (
            <EmptyState
              icon={kind === "series" ? Tv : Film}
              title={anime ? t("No anime catalog in this add-on") : kind === "series" ? t("No series in this add-on") : t("No films in this add-on")}
              action={
                kind === "series" ? (
                  <Button icon={Film} onClick={() => chooseKind("movie")}>
                    {t("Show films")}
                  </Button>
                ) : undefined
              }
            >
              {t("This add-on has no catalog for this tab.")}
            </EmptyState>
          )}

          {ready && !combined && (
            <>
              <div className="mb-6 flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
                {!merged && <label className="relative block w-full max-w-md">
                  <Search size={16} className="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-faint" aria-hidden />
                  <BrowseSearch label={tabSearch} value={query} onChange={setQuery}
                    className="h-10 w-full pl-9"
                  />
                </label>}
                <p className="text-xs leading-relaxed text-muted">
                  {activeCustomCatalog
                    ? t("Sources come from {name}. Check its terms before watching.", { name: activeCustomCatalog.name })
                    : t("Torrent sources use the Archive's own BitTorrents; HTTPS is there as a fallback.")}
                </p>
              </div>

              {catalogError && <ErrorState error={catalogError} onRetry={() => void loadCatalog()} />}

              {!catalogError && metas.length === 0 && searching && (
                <div className="flex items-center gap-3 rounded-2xl border border-line bg-surface p-6 text-sm text-muted" role="status">
                  <LoaderCircle size={18} className="animate-spin text-accent" aria-hidden />
                  {debounced
                    ? activeCustomCatalog
                      ? t("Searching {name}…", { name: activeCustomCatalog.name })
                      : t("Searching Streams…")
                    : t("Loading titles…")}
                </div>
              )}

              {!catalogError && metas.length === 0 && !searching && (
                <EmptyState
                  icon={Popcorn}
                  title={anime || merged ? t("Nothing found") : debounced ? t("No films found") : kind === "series" ? t("No series in the catalog") : t("No films in the catalog")}
                  action={
                    debounced ? (
                      <Button
                        icon={RefreshCw}
                        onClick={() => {
                          setQuery("");
                          setDebounced("");
                        }}
                      >
                        {t("Clear search")}
                      </Button>
                    ) : undefined
                  }
                >
                  {debounced
                    ? anime ? t("No loaded anime titles match “{query}”.", { query: debounced })
                      : t("Nothing matched “{query}”. Try a shorter title or an actor's name.", { query: debounced })
                    : t("The add-on's catalog is empty right now.")}
                </EmptyState>
              )}

              {metas.length > 0 && (
                <StreamGrid metas={metas} onOpen={openTitle}
                  label={anime ? t("Anime") : merged ? t("Movies, TV shows and anime") : t("Open films")} />
              )}
              {(metas.length > 0 || hasMore) && (
                <div className="mt-8 flex items-center justify-center gap-3">
                  {searching && (
                    <span className="flex items-center gap-2 text-sm text-muted" role="status">
                      <LoaderCircle size={16} className="animate-spin text-accent" aria-hidden />
                      {t("Loading more…")}
                    </span>
                  )}
                  {hasMore && !catalogLoading && (
                    <Button icon={RefreshCw} onClick={() => void loadCatalog(true)}>
                      {t("Show more")}
                    </Button>
                  )}
                </div>
              )}
            </>
          )}
      </div>
    </>
  );
}

function CombinedSearch({ query, baseUrl, manifest, onOpen, mixedTitles }: {
  query: string;
  baseUrl: string;
  manifest: AddonManifest;
  mixedTitles?: CatalogMeta[];
  onOpen: (item: CatalogMeta, button: HTMLButtonElement) => void;
}) {
  const [debounced, setDebounced] = useState("");
  useEffect(() => {
    const timer = setTimeout(() => setDebounced(query), 180);
    return () => clearTimeout(timer);
  }, [query]);
  const ready = query === debounced;
  const results = useStreamSearch(ready ? query : "", { baseUrl, manifest });
  if (!ready) return <p role="status" className="text-sm text-muted">{t("Searching Streams…")}</p>;
  const term = query.toLowerCase();
  const mixed = mixedTitles && mergeTitles([
    results.movie, results.series, mixedTitles.filter((m) => m.name.toLowerCase().includes(term)),
  ], "popular");
  if (!results.pending && !results.failed && !results.movie.length && !results.series.length && !mixed?.length) {
    return (
      <EmptyState icon={Popcorn} title={t("Nothing found")}>
        {t("Nothing matched “{query}”. Try a shorter title or an actor's name.", { query })}
      </EmptyState>
    );
  }
  return <StreamSearchResults key={query} results={results} onOpen={onOpen} mixed={mixed} />;
}

function StreamDetail({
  baseUrl,
  item,
  pluginId,
  provider,
  debrid,
  addons,
  fromLibrary,
  fromCalendar,
  resume,
  onBack,
}: {
  baseUrl: string;
  item: CatalogMeta;
  pluginId?: string | null;
  provider: string;
  debrid: DebridConnection | undefined;
  addons?: StremioAddon[];
  fromLibrary?: LibraryStream;
  fromCalendar: boolean;
  resume: StreamResume | null;
  onBack: () => void;
}) {
  const navigate = useNavigate();
  const [meta, setMeta] = useState<AddonMeta | null>(null);
  const [videos, setVideos] = useState<SeriesVideo[]>([]);
  const [videoId, setVideoId] = useState<string | null>(null);
  const [metaLoading, setMetaLoading] = useState(true);
  const [metaError, setMetaError] = useState<Error | null>(null);
  const [prefs] = useState(playPreferences);
  const [primaryResult, setPrimary] = useState<{ key: string; streams?: AddonStream[]; error?: Error }>();
  const [quality, setQuality] = useState<string | null>(null);
  const [playProblem, setPlayProblem] = useState<{ location: string; problem: Problem }>();
  const [starting, setStarting] = useState<{ url: string; viaDebrid: boolean; reason?: string; retry?: boolean } | null>(null);
  const [run, setRun] = useState(0);

  const [delayedStart, setDelayedStart] = useState<typeof starting>(null);
  useEffect(() => {
    if (!starting) return;
    const timeout = setTimeout(() => setDelayedStart(starting), 3000);
    return () => clearTimeout(timeout);
  }, [starting]);

  const titleLocation = streamLocation(provider, item, null);
  const { progress, ready: progressReady, error: progressError } = useStreamProgress(titleLocation);
  const hideSpoilers = useSettings(s => s.settings?.interface.hide_spoilers);
  const [marking, setMarking] = useState(false);
  async function mark(list: SeriesVideo[], watched: boolean) {
    setMarking(true);
    try {
      remember();
      await backend.setStreamWatched(titleLocation, list.map((v) => [v.season, v.episode]), watched);
    } catch (e) { toast.error(errorText(e)); }
    finally { setMarking(false); }
  }
  const wanted = resume?.episode;
  const backButton = useRef<HTMLButtonElement>(null);
  const playActions = useRef<HTMLDivElement>(null);
  const awaitingFirstAction = useRef(true);
  const sources = useRef<HTMLElement>(null);
  const scrolled = useRef(false);
  const opening = useRef<AbortController | null>(null);
  const playOrigin = useRef<HTMLElement | null>(null);
  const cancelStart = () => {
    opening.current?.abort();
    opening.current = null;
    setStarting(null);
    requestAnimationFrame(() => playOrigin.current?.focus({ preventScroll: true }));
  };
  // A slow torrent can finish resolving after Back or a change of episode.
  useEffect(() => {
    setStarting(null);
    return () => { opening.current?.abort(); opening.current = null; };
  }, [videoId]);

  // Metadata and the episode list come first for a series; a film can play
  // even when its detail request fails, so that error is not fatal there.
  useEffect(() => {
    const controller = new AbortController();
    setMetaLoading(true);
    setMetaError(null);
    fetchAddonMeta(baseUrl, item.type, item.id, controller.signal)
      .then((details) => {
        if (controller.signal.aborted) return;
        setMeta(details);
        const list = (details.videos ?? []).filter(v => !upcoming(v)).sort(episodeOrder);
        setVideos(list);
        if (item.type === "series") {
          const { snapshot } = usePlayer.getState();
          const playing = isActive(snapshot) ? snapshot.location : null;
          const suggested = fromLibrary?.episode;
          const watched = new Set(fromLibrary?.watchedWithoutCatalogue);
          const preferred = wanted
            ? list.find((v) => v.season === wanted.season && v.episode === wanted.episode)
            : ((fromLibrary?.quick || fromCalendar) && suggested && list.find((v) => v.season === suggested.season && v.episode === suggested.episode))
              || (playing && list.find((v) => playing === streamLocation(provider, item, v)))
              || (suggested && list.find((v) => v.season === suggested.season && v.episode === suggested.episode))
              || (watched.size > 0 ? list.find((v) => !watched.has(streamLocation(provider, item, v))) : undefined);
          setVideoId((previous) => previous && list.some((v) => v.id === previous) ? previous : preferred?.id ?? null);
        }
      })
      .catch((e) => {
        if (controller.signal.aborted) return;
        if (item.type === "series") {
          setMetaError(e as Error);
          setVideos([]);
          setVideoId(null);
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) setMetaLoading(false);
      });
    return () => controller.abort();
  }, [baseUrl, item, provider, run, wanted, fromLibrary, fromCalendar]);

  // The initial choice follows the most recent unfinished episode. Once
  // chosen, progress events must never move focus to a different episode.
  useEffect(() => {
    if (videoId || wanted || !videos.length || !progressReady) return;
    const episodes = new Map(videos.map(v => [streamLocation(provider, item, v), v]));
    const partial = [...progress.values()].find(row => row.positionMs > 0 && episodes.has(row.location));
    const first = (partial && episodes.get(partial.location))
      || videos.find(v => !progress.get(streamLocation(provider, item, v))?.watched)
      || videos[0];
    if (first) setVideoId(first.id);
  }, [videoId, wanted, videos, progress, progressReady, item, provider]);

  const streamItemId = item.type === "series" ? videoId : item.id;
  // Never render the previous episode's sources, even for the render
  // before the abort effect for a changed episode has run.
  const primaryKey = JSON.stringify([baseUrl, item.type, streamItemId, run]);
  const currentResult = primaryResult?.key === primaryKey ? primaryResult : null;
  const primary = currentResult?.streams ?? null;
  const primaryError = currentResult?.error ?? null;
  const primaryLoading = !!streamItemId && !currentResult;
  useEffect(() => {
    if (!streamItemId) return;
    const controller = new AbortController();
    fetchAddonStreams(baseUrl, item.type, streamItemId, controller.signal)
      .then((found) => {
        if (controller.signal.aborted) return;
        setPrimary({ key: primaryKey, streams: found.streams });
      })
      .catch((e) => {
        if (controller.signal.aborted) return;
        setPrimary({ key: primaryKey, error: e as Error });
      });
    return () => controller.abort();
  }, [baseUrl, item.type, streamItemId, primaryKey]);

  const selectedVideo = videos.find((v) => v.id === videoId) ?? null;
  const imdbVideo = videoIdFor(item, meta, selectedVideo);
  const location = streamLocation(provider, item, selectedVideo);
  const [failed, setFailed] = useState<CloudFailure[]>(resume?.cloudFailure ? [resume.cloudFailure] : []);
  const excluded = useMemo(() => new Set(failed.filter((f) => f.location === location).map((f) => f.key)),
    [failed, location]);
  const recovery = excluded.size > 0;
  const [retry, setRetry] = useState(0);
  const remote = useStremioSources(addons ?? NO_ADDONS, item.type, imdbVideo, run + (recovery ? retry + 1 : 0));
  const extra = remote.data?.streams;
  const streams = useMemo(() => extra?.length
    ? [...extra.filter((s) => s.stremio?.cached), ...(primary ?? []), ...extra.filter((s) => !s.stremio?.cached)]
    : primary, [primary, extra]);
  const streamsLoading = primaryLoading && !extra?.length;
  const streamsError = extra?.length ? null : primaryError;
  const resuming = resume && (!wanted || (selectedVideo?.season === wanted.season && selectedVideo.episode === wanted.episode));
  useEffect(() => {
    if (resuming && !fromLibrary?.quick && !metaLoading && !streamsLoading && !scrolled.current) {
      scrolled.current = true;
      sources.current?.scrollIntoView?.({ block: "start" });
      if (isTv() && document.activeElement === backButton.current) {
        sources.current?.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus({ preventScroll: true });
      }
    }
  }, [resuming, fromLibrary, metaLoading, streamsLoading]);

  const seasons = [...new Set(videos.map((v) => v.season))].sort((a, b) => a - b);
  const activeSeason = selectedVideo?.season ?? seasons[0] ?? 0;
  const seasonVideos = videos.filter((v) => v.season === activeSeason);

  const availableQualities = new Set((streams ?? []).map((s) => s.quality));
  const extraQualities = [...availableQualities].filter((q) => q && q !== CHROMECAST && !(FIXED_QUALITIES as readonly string[]).includes(q));
  const qualityOptions = [...FIXED_QUALITIES, ...extraQualities];
  const castFilter = quality === CHROMECAST;
  const { castSources, checkable } = useMemo(() => {
    const castSources: AddonStream[] = [];
    const checkable: AddonStream[] = [];
    for (const stream of streams ?? []) {
      const support = chromecastSupport(stream);
      if (support === "likely") castSources.push(stream);
      if (support === "unknown" && (pluginId || stream.addonId) && stream.kind === "torrent") checkable.push(stream);
    }
    return { castSources, checkable };
  }, [streams, pluginId]);
  // Scope reports to this retry rather than reusing the failed lookup's cache.
  const rdConnection = useMemo(() => recovery && debrid ? { ...debrid } : debrid,
    [debrid, recovery, retry]);
  const rd = useRDPlus(streams, rdConnection ?? null, location);
  const [order, setOrder] = useState<SourceOrder>(savedOrder);
  const [onlyCached, setOnlyCached] = useState(false);
  const hasAddonHits = !!extra?.some((s) => s.stremio?.cached);
  const showRD = rd.enabled || hasAddonHits || recovery;
  const rdFilter = recovery || (showRD && onlyCached);
  const showAll = () => {
    setFailed([]);
    setOnlyCached(false);
    setQuality(null);
  };
  const cachedSource = useCallback((s: AddonStream) => s.stremio?.cached || rd.cached(s), [rd.cached]);
  const language = useSettings((s) => s.settings?.playback.audio_languages[0]);
  const lastAudio = preferredAudio(location, 1)?.language;
  const ranking = useMemo(() => ({ episode: selectedVideo, language: prefs.languages ? lastAudio ?? language : undefined }),
    [selectedVideo, prefs.languages, lastAudio, language]);
  const { ordered, mismatches } = useMemo(() => {
    const byQuality = castFilter ? castSources : (streams ?? []).filter((s) => !quality || s.quality === quality);
    const candidates = rdFilter ? byQuality.filter(cachedSource) : byQuality;
    const mismatches = candidates.filter((s) => episodeRank(s, selectedVideo) < 0);
    const ordered = orderedSources(recovery ? candidates.filter((s) => {
      const key = cloudSourceKey(s);
      return !key || !excluded.has(key);
    }) : candidates, order, cachedSource, ranking);
    return { ordered, mismatches };
  }, [castFilter, castSources, streams, quality, rdFilter, cachedSource, selectedVideo, recovery, excluded, order, ranking]);

  const title = meta?.name ?? item.name;
  const discovery = useLocation().state?.discover as {location:string;active:Filter[];label?:string} | undefined;
  const description = meta?.description ?? item.description;
  const poster = meta?.poster ?? item.poster;
  const fullTitle = selectedVideo ? `${title} · ${episodeCode(selectedVideo.season, selectedVideo.episode)} · ${selectedVideo.title}` : title;
  useEffect(() => {
    if (streams && (item.type === "movie" || selectedVideo)) rememberSources(location,fullTitle,streams);
  },[location,streams,fullTitle,item.type,selectedVideo]);
  const year = Number((meta?.releaseInfo ?? item.releaseInfo)?.match(/\d{4}/)?.[0]) || null;
  const info = useMemo(() => streamShow({ location: titleLocation, title, year, poster: poster ?? null }),
    [titleLocation, title, year, poster]);
  const calendar = useMemo(() => {
    if (item.type !== "series" || meta?.id !== item.id || meta.type !== "series" || !progressReady || progressError || metaLoading || metaError) return;
    const seen = new Set([...progress.values()].filter(p => p.watched && p.location.startsWith(titleLocation + "/"))
      .map(p => p.location.slice(titleLocation.length + 1)));
    return streamedEpisodes(meta.videos ?? [], seen);
  }, [item, meta, titleLocation, progress, progressReady, progressError, metaLoading, metaError]);
  useEffect(() => {
    if (calendar && getShow(titleLocation)) saveShow(info, calendar, "refresh");
  }, [calendar, info, titleLocation]);
  const upcomingEpisodes = useMemo(() => (meta?.videos ?? []).filter(e => upcoming(e)).sort(episodeOrder), [meta]);
  const remember = useCallback(() => {
    void rememberCatalogue({ location: titleLocation, title, year, poster: poster ?? null }, videos)
      .catch(() => { /* An optional catalogue update must never block playback. */ });
  }, [titleLocation, title, year, poster, videos]);
  // Fill in older history and refresh the episode list when a series changes.
  useEffect(() => {
    if (meta && progress.size > 0) remember();
  }, [meta, progress.size, remember, videos.length]);
  function tracksForCopy() {
    const { snapshot } = usePlayer.getState();
    const active = snapshot?.location === location && isActive(snapshot) ? playingTracks(snapshot) : undefined;
    return downloadTracks(location, active);
  }
  const [saving, setSaving] = useState(false);
  const [savedRevision, setSavedRevision] = useState(0);
  const saved = useLoad(async () => {
    if (!streamItemId) return null;
    const [bookmarks, replay] = await Promise.all([backend.savedStreams(location), backend.streamReplay(location)]);
    return { location, bookmark: bookmarks.find((row) => row.location === location), replay };
  }, [location, streamItemId, savedRevision]);
  const verifiedKey = usePlayer((p) => p.snapshot?.location === location && !p.snapshot.idle
    && p.snapshot.hasVideo && !p.snapshot.checkingResume && !p.snapshot.resumeReview
    && !p.snapshot.buffering && !p.cloudFailure ? p.playingCloudKey : undefined);
  const prior = saved.data?.location === location ? saved.data : null;
  const bookmark = prior?.bookmark;
  // A renewed signed URL may now be far down the provider's source list.
  const filteredStreams = useMemo(() => {
    if (discovery?.location === location) {
      const language = discovery.active.filter(f => f === "text" || f === "spoken");
      const rank = (s: AddonStream) => {
        const verdict = match({audio:s.audioLanguages, text:s.subtitleLanguages}, language, null);
        const label = [s.kind === "torrent" ? "BitTorrent" : "HTTPS", s.quality].filter(Boolean).join(" · ");
        return (verdict === "yes" ? 4 : verdict === "unknown" ? 2 : 0) + Number(label === discovery.label);
      };
      return [...ordered].sort((a,b) => rank(b) - rank(a));
    }
    if (!resuming || !bookmark) return ordered;
    const index = ordered.findIndex((stream) => sameSource(bookmark, stream));
    if (index <= 0) return ordered;
    return [ordered[index]!, ...ordered.slice(0, index), ...ordered.slice(index + 1)];
  }, [ordered, resuming, bookmark, discovery, location]);

  const downloads = useDownloads();
  const copy = downloads.data?.find((d) => d.streamLocation === location);
  const bookmarkFor = (stream: AddonStream) => ({
    location, title: fullTitle, year, poster: poster || selectedVideo?.thumbnail || null,
    kind: stream.kind, quality: stream.quality, filename: stream.filename,
    source: permanentSource(stream, !!pluginId || !!stream.addonId),
  });

  const download = async (stream: AddonStream) => {
    setSaving(true);
    try {
      const added = await backend.downloadStream(bookmarkFor(stream), stream.url);
      saveOfflineTracks(added.id, location, tracksForCopy());
      remember();
      toast.success(t("Added to Downloads"));
      setSavedRevision((n) => n + 1);
      await downloads.reload();
    } catch (e) {
      toast.error(errorText(e));
    } finally {
      setSaving(false);
    }
  };

  const toggleSave = async (stream: AddonStream, remove: boolean) => {
    setSaving(true);
    try {
      if (remove) {
        await backend.removeSavedStream(location);
        toast.info(t("Removed from library"));
      } else {
        await backend.saveStream(bookmarkFor(stream));
        remember();
        toast.success(selectedVideo ? t("Saved to TV Shows") : t("Saved to Movies"));
      }
      setSavedRevision((n) => n + 1);
    } catch (e) {
      toast.error(errorText(e));
    } finally {
      setSaving(false);
    }
  };

  const subtitle = useSettings((s) => s.settings?.subtitles.auto_select ? s.settings.subtitles.languages[0] : undefined);
  const remembered = preferences(location).subtitle;
  const textLanguage = remembered === undefined ? subtitle : remembered?.language;
  const failedReplay = !!resuming && resume?.failedReplay;
  const maxAttempts = prefs.retry ? (failedReplay && fromLibrary?.quick ? 2 : 3) : 1;
  const choices = useMemo(() => prior ? automaticSources(filteredStreams, {
    episode: selectedVideo, imdbVideo, cached: cachedSource, verifiedKey, audio: ranking.language, keepAudio: !!lastAudio,
    subtitles: textLanguage, bookmark, replay: prior.replay, failedReplay,
  }, prefs).slice(0, maxAttempts) : [], [prior, filteredStreams, selectedVideo, imdbVideo, cachedSource,
    verifiedKey, ranking.language, lastAudio, textLanguage, bookmark, prefs, maxAttempts, failedReplay]);
  const suggestion = choices[0];
  const pending = primaryLoading || !addons || debrid === undefined || !!remote.data?.pending
    || (remote.supported && (metaLoading || (!!imdbVideo && !remote.data)))
    || rd.loading || (!prior && !saved.error);
  const point = progress.get(location)?.positionMs || (resuming ? resume.positionMs : 0);
  const playing = usePlayer(({ snapshot: s }) => !recovery && !quality && !rdFilter && isActive(s) && s.hasVideo
    && s.location === location && !s.buffering && !s.checkingResume && !s.resumeReview ? (s.paused ? "paused" : "playing") : null);
  const action = playing ? (playing === "paused" ? t("Resume") : t("Now playing"))
    : point > 0 ? t("Resume at {time}", { time: formatTime(point / 1000) }) : t("Play now");
  const quick = useRef(false);
  const waitUntil = useRef(0);
  // The left column contains a poster. Geometric D-pad navigation from
  // Back would jump over Play and land on Mark season watched.
  useEffect(() => {
    if (!isTv()) return;
    return onRemote((key) => {
      if (key !== "ArrowDown" || document.activeElement !== backButton.current) return false;
      const first = playActions.current?.querySelector<HTMLButtonElement>("button:not(:disabled)");
      if (!first) return false;
      focusOn(first);
      return true;
    });
  }, []);
  useLayoutEffect(() => {
    if (!isTv() || !awaitingFirstAction.current || resuming || fromLibrary?.quick
        || !streamItemId || (pending && !playing && !suggestion)) return;
    awaitingFirstAction.current = false;
    if (document.activeElement !== backButton.current) return;
    const first = playActions.current?.querySelector<HTMLButtonElement>("button:not(:disabled)");
    if (first) focusOn(first);
  }, [resuming, fromLibrary, streamItemId, pending, playing, suggestion]);
  useEffect(() => {
    // Consume on arrival, including when Back is pressed during lookup.
    // Re-entering this history entry must never silently start a video.
    if (consumeQuickPlay(fromLibrary)) quick.current = true;
  }, [fromLibrary]);
  const chooseEpisode = (id: string) => {
    quick.current = false;
    opening.current?.abort();
    setVideoId(id);
  };
  const showSources = () => {
    quick.current = false;
    sources.current?.scrollIntoView?.({ block: "start" });
    const first = isTv() && sources.current?.querySelector<HTMLButtonElement>("button:not(:disabled)");
    (first || sources.current)?.focus({ preventScroll: true });
  };

  const start = async (attempts: Pick<Choice, "stream" | "viaDebrid" | "reason">[], automatic: boolean) => {
    setPlayProblem(undefined);
    const clickedAt = quick.current ? fromLibrary?.clickedAt : playTimestamp();
    quick.current = false;
    const previous = usePlayer.getState().snapshot;
    const request = new AbortController();
    playOrigin.current = document.activeElement as HTMLElement | null;
    opening.current?.abort();
    opening.current = request;
    const failures: CloudFailure[] = [];
    try {
      // Reuse an already loaded file, including its current tracks, cast
      // session and position. Only an explicit manual choice reopens it.
      if (automatic && playing && isActive(previous) && previous.location === location) {
        if (previous.paused) await usePlayer.getState().send({ type: "play" });
        if (!request.signal.aborted) navigate("/player");
        return;
      }
      // Freeze the permitted list at Play. A late provider cannot extend it.
      const selections = attempts.map(({ stream, viaDebrid }) => ({
        location, clickedAt, title: fullTitle, year, images: [selectedVideo?.thumbnail, meta?.background, item.background, meta?.poster, item.poster],
        kind: stream.kind, quality: stream.quality, container: stream.container, codecs: stream.codecs,
        stremio: stream.stremio, addonId: stream.addonId, automatic,
        viaDebrid, baseUrl, meta: meta ?? undefined, filename: stream.filename, source: stream.url,
        edition: [stream.filename, stream.title, stream.url.split(/[?#]/)[0]?.split("/").pop()].join(" "),
        torrent: (!!pluginId || !!stream.addonId) && stream.kind === "torrent",
      }));
      for (const [index, { stream, viaDebrid, reason }] of attempts.entries()) {
        if (request.signal.aborted) return;
        setStarting({ url: stream.url, viaDebrid, reason, retry: index > 0 });
        try {
          const result = await playCatalogueStream(selections[index]!, request.signal,
            resuming ? resume?.previous : undefined, false, automatic ? selections.slice(index + 1) : []);
          if (!result || request.signal.aborted) return;
          remember();
          if (index > 0 || (automatic && (recovery || failedReplay))) toast.info(t("Switched source · {reason}", { reason }));
          // AppLayout already opens new videos on Android. A second push
          // makes Back land on another player instead of the episode list.
          const current = usePlayer.getState().snapshot;
          const alreadyPlaying = isActive(previous) && previous.hasVideo && previous.location === location;
          if (isAndroid() && !alreadyPlaying && isActive(current) && current.hasVideo && current.location === location) return;
          navigate("/player");
          return;
        } catch (e) {
          if (request.signal.aborted) return;
          if (!(e instanceof UnavailableSource)) throw e;
          if (e instanceof UnavailableCloudSource) failures.push(e.failure);
        }
      }
      if (failures.length) {
        setFailed((old) => [...old, ...failures]);
        setQuality(null);
        setRetry((n) => n + 1);
      }
      if (automatic) toast.info(t("No matching source could start. Choose a source manually."));
      showSources();
    } catch (e) {
      if (!request.signal.aborted) {
        const problem = classifyFailure(e);
        if (problem !== "failed") setPlayProblem({ location, problem });
        toast.error(errorText(e));
      }
    } finally {
      if (opening.current === request) {
        opening.current = null;
        setStarting(null);
      }
    }
  };
  const play = (stream: AddonStream, viaDebrid = false) => start([{ stream, viaDebrid, reason: "" }], false);
  const licenseUrl = meta?.["x-kinora"]?.licenseUrl;
  useEffect(() => {
    if (!quick.current || !streamItemId || starting) return;
    if (fromLibrary?.episode && (fromLibrary.episode.season !== selectedVideo?.season || fromLibrary.episode.episode !== selectedVideo.episode)) return;
    if (playing) { void start([], true); return; }
    if (!prior && !saved.error) return;
    if (pending && !suggestion) return;
    if (!suggestion) {
      showSources();
      toast.info(t("Choose a source manually to play this title."));
      return;
    }
    const prefersOther = prefs.delivery === "cloud" ? !cachedSource(suggestion.stream)
      : prefs.delivery === "direct" && cachedSource(suggestion.stream);
    if (pending && (bookmark || prior?.replay || prefersOther) && !suggestion.preferred) {
      // Share a single deadline across waves of results. An exact match
      // can start immediately, even when another provider is still busy.
      waitUntil.current ||= performance.now() + 300;
      const timer = setTimeout(() => { if (quick.current) void start(choices, true); }, Math.max(0, waitUntil.current - performance.now()));
      return () => clearTimeout(timer);
    }
    void start(choices, true);
  });

  const [queueLength, setQueueLength] = useState("3");
  const [queueAudio, setQueueAudio] = useState("");
  const [queueSubtitle, setQueueSubtitle] = useState("");
  const [editingQueue, setEditingQueue] = useState(false);
  const languages = useLanguageOptions();
  const queueOptions = [{ value: "", label: t("Use playback preferences") }, ...languages];
  const queueSupported = (s: AddonStream) => !rdFilter && !s.stremio && canDownload(s.kind, s.url)
    && (s.kind === "direct" || pluginId || s.addonId);
  const following = selectedVideo && nextEpisode(meta?.videos ?? videos, selectedVideo);
  const queueAbort = useRef<AbortController | null>(null);
  useEffect(() => () => {
    queueAbort.current?.abort();
    queueAbort.current = null;
    setSaving(false);
  }, [location]);
  const enqueueFollowing = async (stream: AddonStream, travel = false) => {
    if (!selectedVideo || !meta) return;
    const controller = new AbortController();
    queueAbort.current = controller;
    setSaving(true);
    try {
      const tracks = tracksForCopy();
      if (queueAudio) tracks.audio = { language: queueAudio, forced: false, sdh: false };
      if (queueSubtitle) tracks.subtitle = queueSubtitle === "off" ? null
        : { language: queueSubtitle, forced: false, sdh: false };
      if (travel) {
        if (tracks.audio === undefined && ranking.language) tracks.audio = {language:ranking.language, forced:false, sdh:false};
        if (tracks.subtitle === undefined && textLanguage) tracks.subtitle = {language:textLanguage, forced:false, sdh:false};
        const plan = { location, title, count:Number(queueLength), kind:stream.kind, quality:stream.quality, estimate:stream.size, tracks };
        changePlan(location, plan);
        remember();
        toast.success(t("Travel queue saved in Downloads."));
        await refill(plan, meta);
        void downloads.reload();
        return;
      }
      const count = await queueFollowing({
        ...stream, year, meta, baseUrl, location, torrent: stream.kind === "torrent" && !!(pluginId || stream.addonId),
        audioLanguage: ranking.language,
      }, controller.signal, Number(queueLength), tracks);
      if (!controller.signal.aborted) {
        if (count) {
          remember();
          setSavedRevision(n => n + 1);
          toast.success(t("Queued {count} episodes", { count }));
        } else toast.info(t("No new downloadable episodes found."));
        void downloads.reload();
      }
    } catch (e) {
      if (!controller.signal.aborted) toast.error(errorText(e));
    } finally { if (queueAbort.current === controller) setSaving(false); }
  };
  const seasonWatched = seasonVideos.every((v) => progress.get(streamLocation(provider, item, v))?.watched);
  const sourceName = meta?.["x-kinora"]?.sourceName;
  const archiveUrl = meta?.["x-kinora"]?.archiveUrl ?? meta?.["x-kinora"]?.pageUrl ?? meta?.externalUrl;
  const sourcesBusy = streamsLoading || (item.type === "series" && metaLoading);

  return (
    <>
      {starting && <Dialog open title={t("Starting…")} onClose={cancelStart}>
        {starting.reason && <p className="mb-3 text-sm text-muted" role="status">
          {starting.retry && <span className="mb-1 block text-accent">{t("Trying another matching source…")}</span>}
          {starting.reason}
        </p>}
        {delayedStart === starting && <Button variant="primary" onClick={() => {
          cancelStart();
          sources.current?.scrollIntoView?.({ block: "start" });
        }}>{t("Choose another source")}</Button>}
        <Button autoFocus onClick={cancelStart}>{t("Cancel")}</Button>
      </Dialog>}
      <button
        ref={backButton}
        type="button"
        autoFocus={isTv()}
        onBlur={() => { awaitingFirstAction.current = false; }}
        onClick={onBack}
        className="mb-6 inline-flex min-h-11 items-center gap-2 rounded-lg text-sm font-medium text-muted transition-colors hover:text-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
      >
        <ArrowLeft size={16} aria-hidden />
        {fromLibrary ? t("Back") : item.type === "series" ? t("Back to shows") : t("Back to films")}
      </button>

      <div className="mb-8 grid grid-cols-[clamp(5rem,27vw,9rem)_minmax(0,1fr)] gap-x-4 md:grid-cols-[210px_minmax(0,1fr)] md:grid-rows-[auto_1fr] md:gap-x-6">
        <StreamPoster src={poster} title={title} captioned className="w-full self-start shadow-card ring-1 ring-line md:row-span-2" />
        <div className="min-w-0 self-center md:self-start">
          <h2 className="font-display text-2xl font-semibold tracking-tight [overflow-wrap:anywhere]">{title}</h2>
          <div className="mt-1.5 flex flex-wrap items-center gap-2 text-sm text-muted">
            {meta?.releaseInfo && <span>{meta.releaseInfo}</span>}
            {meta?.releaseInfo && <span aria-hidden>·</span>}
            <span>{item.type === "series" ? t("TV series") : t("Film")}</span>
            <span aria-hidden>·</span>
            <span>{sourceName ?? t("Internet Archive")}</span>
            {licenseUrl && (
              <>
                <span aria-hidden>·</span>
                <span className="rounded-full border border-line px-2 py-0.5 text-xs">{licenseLabel(licenseUrl)}</span>
              </>
            )}
          </div>
        </div>
        <div className="col-span-2 min-w-0 md:col-span-1">
          {streamItemId && <div className="mt-4">
            <div ref={playActions} className="flex flex-wrap gap-2">
              {(playing || suggestion || pending) && (
                <Button variant="primary" icon={playing || suggestion ? Play : LoaderCircle}
                  className="min-h-11 max-w-full phone:grow" disabled={(!playing && !suggestion) || !!starting}
                  onClick={() => void start(choices, true)} aria-describedby="play-reason">
                  {selectedVideo ? action + " " + episodeCode(selectedVideo.season, selectedVideo.episode) : action}
                </Button>
              )}
              <Button className="min-h-11 phone:grow" variant={playing || suggestion || pending ? "secondary" : "primary"}
                icon={SlidersHorizontal} onClick={showSources}>
                {t("Choose source")}
              </Button>
            </div>
            <p className="mt-2 text-xs leading-relaxed text-muted" id="play-reason">
              {playing ? t("Continue with the current source and tracks.")
                : suggestion?.reason ?? (pending ? t("Looking up sources…") : t("Choose a source manually to play this title."))}
            </p>
          </div>}
          <div className="mt-4 flex flex-wrap items-baseline gap-2">
            <SaveStreamTitle item={{ location: titleLocation, title, year, poster: poster ?? null }} onSave={remember} />
            {item.type === "series" && <FollowShow info={info} episodes={calendar} disabled={!calendar} />}
            {(item.type === "movie" || selectedVideo) && <>
              <QueueToggle location={location} guide={{location: titleLocation, title, year, poster: null,
                episodes: videos.map(v => [v.season, v.episode])}} />
              <div className="max-w-full"><VersionPicker location={location} title={fullTitle} /></div>
            </>}
            {item.type === "movie" && <StreamWatch location={titleLocation} saved={progress.get(titleLocation)} />}
          </div>
          {description && <p className="mt-4 max-w-3xl text-sm leading-relaxed text-muted">{description}</p>}
          {meta?.credits && (
            <p className="mt-3 text-xs text-faint">
              {t("Credits")}: {meta.credits}
            </p>
          )}
          {archiveUrl && (
            <p className="mt-3 flex items-center gap-1.5 text-xs text-faint">
              <ExternalLink size={12} aria-hidden />
              <span className="break-all">{archiveUrl}</span>
            </p>
          )}
        </div>
      </div>

      {item.type === "series" && metaError && (
        <ErrorState error={metaError} onRetry={() => setRun((n) => n + 1)} />
      )}

      {item.type === "series" && metaLoading && !metaError && (
        <div className="mb-8 flex items-center gap-3 rounded-2xl border border-line bg-surface p-6 text-sm text-muted" role="status">
          <LoaderCircle size={18} className="animate-spin text-accent" aria-hidden />
          {t("Looking up episodes…")}
        </div>
      )}

      {item.type === "series" && !metaLoading && !metaError && !!upcomingEpisodes.length && (
        <section className="mb-6" aria-label={t("Upcoming")}>
          <h2 className="mb-2 text-lg font-semibold">{t("Upcoming")}</h2>
          <ul className="divide-y divide-line rounded-xl border border-line bg-surface px-4">
            {upcomingEpisodes.map(e => <li key={e.id} className="flex items-center gap-3 py-3 text-sm">
              <span className="text-accent">{episodeCode(e.season, e.episode)}</span>
              <span className="min-w-0 flex-1 truncate">{e.title}</span>
              <time className="text-muted" dateTime={e.released}>
                {new Date(e.released!.length === 10 ? e.released + "T12:00" : e.released!).toLocaleDateString(locale(), { dateStyle: "medium" })}
              </time>
            </li>)}
          </ul>
        </section>
      )}
      {item.type === "series" && !metaLoading && !metaError && videos.length === 0 && !upcomingEpisodes.length && (
        <EmptyState icon={Tv} title={t("No episodes found")}>
          {t("The add-on found no playable episodes for this series.")}
        </EmptyState>
      )}

      {wanted && !videoId && !metaLoading && !metaError && videos.length > 0 && (
        <p role="alert" className="mb-4 text-sm text-accent">
          {t("{episode} is unavailable. Your position is saved.", { episode: episodeCode(wanted.season, wanted.episode) })}
        </p>
      )}

      {videos.length > 0 && (
        <section aria-label={t("Episodes")} className="mb-8">
          <div className="mb-3 flex flex-wrap items-baseline justify-between gap-2">
            <h2 className="text-lg font-semibold tracking-tight">{t("Episodes")}</h2>
            {progressReady && !progressError && <span className="text-xs text-muted">
              {showCount(videos.filter(v => !progress.get(streamLocation(provider, item, v))?.watched).length)}
            </span>}
            <span className="text-xs text-faint">
              {videos.length === 1 ? t("1 episode") : t("{n} episodes", { n: videos.length })}
            </span>
          </div>

          {!!seasonVideos.length && <Button className="mb-3" disabled={marking}
            onClick={() => void mark(seasonVideos, !seasonWatched)}>
            {seasonWatched ? t("Mark season unwatched") : t("Mark season watched")}
          </Button>}
          {seasons.length > 1 && (
            <div role="group" aria-label={t("Seasons")} className="mb-3 flex flex-wrap gap-2">
              {seasons.map((s) => (
                <button
                  key={s}
                  type="button"
                  aria-pressed={s === activeSeason}
                  onClick={() => {
                    const first = videos.find((v) => v.season === s);
                    if (first) chooseEpisode(first.id);
                  }}
                  className={clsx(
                    "inline-flex h-8 items-center rounded-full border px-3 text-xs font-semibold transition-colors focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent",
                    s === activeSeason ? "border-accent/60 bg-accent-soft text-accent" : "border-line text-muted hover:text-fg",
                  )}
                >
                  {t("Season {n}", { n: s })}
                </button>
              ))}
            </div>
          )}

          <div className="grid max-h-80 gap-2 overflow-y-auto pr-1 sm:grid-cols-2 xl:grid-cols-3">
            {seasonVideos.map((v) => {
              const active = v.id === videoId;
              const episodeLocation = streamLocation(provider, item, v);
              const label = `episode-${v.season}-${v.episode}`;
              const watched = !!progress.get(episodeLocation)?.watched;
              return (
                <div key={v.id} className="flex min-w-0 items-center gap-1">
                <button
                  type="button"
                  aria-pressed={active}
                  aria-labelledby={`${label}-code ${label}-title ${label}-progress`}
                  onClick={() => chooseEpisode(v.id)}
                  className={clsx(
                    "flex min-w-0 flex-1 items-center gap-3 rounded-xl border px-3 py-2.5 text-left text-sm transition-colors focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent",
                    active ? "border-accent/60 bg-accent-soft" : "border-line bg-surface hover:border-fg/20",
                  )}
                >
                  <span id={label + "-code"} className={clsx("shrink-0 font-mono text-xs font-semibold", active ? "text-accent" : "text-faint")}>
                    {episodeCode(v.season, v.episode)}
                  </span>
                  <span id={label + "-title"} className="min-w-0 flex-1 truncate" title={v.title}>{v.title}</span>
                  <span id={label + "-progress"} className="shrink-0 empty:hidden">
                    <StreamWatch location={episodeLocation} saved={progress.get(episodeLocation)} />
                  </span>
                </button>
                <IconButton icon={Check} disabled={marking} className={watched ? "text-emerald-400" : "text-muted"}
                  label={(watched ? t("Mark unwatched") : t("Mark watched")) + " " + episodeCode(v.season, v.episode)}
                  onClick={() => void mark([v], !watched)} />
                </div>
              );
            })}
          </div>
        </section>
      )}

      <section ref={sources} tabIndex={-1} aria-label={t("Sources")} className="scroll-mt-4"
        onClickCapture={() => { quick.current = false; }} onChangeCapture={() => { quick.current = false; }}>
        {resuming && (
          <div className="mb-4 flex flex-wrap items-center gap-2 rounded-xl bg-accent-soft p-4 text-sm font-medium text-accent" role="status">
            <span className="w-full truncate text-fg">{title}{selectedVideo && " · " + episodeCode(selectedVideo.season, selectedVideo.episode)}</span>
            <Clock size={16} aria-hidden />
            {resume.positionMs > 0
              ? t("Choose a source to resume at {time}", { time: formatTime(resume.positionMs / 1000) })
              : t("Choose another source")}
          </div>
        )}
        <div className="mb-4 flex flex-wrap items-baseline justify-between gap-2">
          <h2 className="text-lg font-semibold tracking-tight">{t("Sources")}</h2>
          {selectedVideo && (
            <span className="text-xs text-muted">
              {episodeCode(selectedVideo.season, selectedVideo.episode)} · {selectedVideo.title}
            </span>
          )}
        </div>

        {playProblem?.location === location && <PlaybackAdvice problem={playProblem.problem} />}
        {selectedVideo && (!hideSpoilers || progress.get(location)?.watched) && (selectedVideo.overview || validImage(selectedVideo.thumbnail)) && (
          <div className="mb-4 flex flex-wrap items-start gap-3 text-sm leading-relaxed text-muted">
            {validImage(selectedVideo.thumbnail) && <img alt="" className="aspect-video w-48 max-w-full rounded-lg object-cover"
              src={selectedVideo.thumbnail} referrerPolicy="no-referrer" loading="lazy" decoding="async" />}
            {selectedVideo.overview && <p className="min-w-[min(100%,14rem)] flex-1">{selectedVideo.overview}</p>}
          </div>
        )}
        {recovery && (
          <div className="mb-4 rounded-xl border border-line bg-surface p-4 text-sm">
            <p role="status">{t("This Real-Debrid source is no longer available. Choose another source.")}</p>
            <p className="mt-1 text-muted">{t("Only RD+ results are shown. Kinora checks the video when you select it.")}</p>
            <div className="mt-3 flex flex-wrap gap-2">
              <Button icon={RefreshCw} disabled={!!remote.data?.pending || rd.loading}
                onClick={() => setRetry((n) => n + 1)}>{t("Refresh RD+")}</Button>
              <Button variant="ghost" onClick={showAll}>{t("Show all sources")}</Button>
            </div>
          </div>
        )}
        {copy && (
          <Button className="mb-4" icon={copy.status === "done" ? Check : Download}
            onClick={() => navigate("/downloads")} aria-label={t("Manage download for {name}", { name: fullTitle })}>
            {copy.status === "done" ? t("Available offline") : t("Downloads")}
          </Button>
        )}
        {saved.error && <ErrorState error={saved.error} onRetry={saved.reload} />}
        {!streamsLoading && streams && streams.length > 0 && (
          <div role="group" aria-label={t("Quality")} className="mb-5 flex flex-wrap items-center gap-2">
            <span className="mr-1 text-xs font-semibold tracking-wide text-faint uppercase">{t("Quality")}</span>
            <QualityChip active={quality === null && !rdFilter} available onClick={showAll}>
              {t("All")}
            </QualityChip>
            {showRD && (
              <QualityChip active={rdFilter} available onClick={() => recovery ? showAll() : setOnlyCached(!rdFilter)}>
                {rd.loading && <LoaderCircle size={13} className="mr-1 animate-spin" aria-hidden />}RD+
              </QualityChip>
            )}
            <QualityChip active={castFilter} available={castSources.length > 0 || checkable.length > 0} onClick={() => setQuality(CHROMECAST)}>
              <Cast size={14} className="mr-1.5" aria-hidden />{CHROMECAST}
            </QualityChip>
            <div className="flex flex-wrap gap-2">
              {qualityOptions.map((q) => (
                <QualityChip key={q} active={quality === q} available={availableQualities.has(q)} onClick={() => setQuality(q)}>
                  {q}
                </QualityChip>
              ))}
            </div>
          </div>
        )}

        {following && filteredStreams.some(queueSupported) &&
          <details className="mb-4 text-sm text-muted" onToggle={(e) => setEditingQueue(e.currentTarget.open)}>
            <summary className="cursor-pointer py-2">{t("Download after this episode")} · {queueLength}</summary>
            {editingQueue && <div className="flex flex-wrap gap-3 py-2">
              <label className="grid gap-1">{t("Episodes")}
                <Select label={t("Download after this episode")} value={queueLength} onChange={setQueueLength}
                  options={["1", "2", "3"].map((value) => ({ value, label: value }))} />
              </label>
              <label className="grid gap-1">{t("Audio")}
                <Select label={t("Offline audio")} value={queueAudio} onChange={setQueueAudio} options={queueOptions} />
              </label>
              <label className="grid gap-1">{t("Subtitles")}
                <Select label={t("Offline subtitles")} value={queueSubtitle} onChange={setQueueSubtitle}
                  options={[{ value: "off", label: t("Off") }, ...queueOptions]} />
              </label>
              <p className="w-full text-xs">{t("The whole file is saved. Language choices apply when the tracks are available.")}</p>
            </div>}
          </details>}
        {!!streams && streams.length > 1 && (
          <label className="mb-4 flex flex-wrap items-center gap-3 text-sm text-muted">
            {t("Source order")}
            <Select<SourceOrder> label={t("Source order")} value={order}
              onChange={(value) => { setOrder(value); saveOrder(value); }}
              options={[
                { value: "default", label: t("Default order") },
                { value: "fast", label: t("Fast start") },
                { value: "original", label: t("Original quality") },
                { value: "battery", label: t("Save battery") },
                { value: "cached", label: t("RD+ first") },
                { value: "cast", label: t("Chromecast first") },
                { value: "https", label: t("Direct links first") },
                { value: "size", label: t("Smallest file first") },
              ]} />
          </label>
        )}
        {remote.supported && !imdbVideo && !metaLoading && streamItemId && (
          <p className="mb-3 text-xs text-muted">{t("Stremio add-ons need an IMDb ID for this title.")}</p>
        )}
        {!!remote.data?.pending && <p role="status" className="mb-3 text-xs text-muted">{t("Looking up Stremio sources…")}</p>}
        {remote.data?.errors.map((error, i) => <p role="status" key={i} className="mb-3 text-xs text-muted">
          {error} <button type="button" className="text-accent" onClick={() => setRun((n) => n + 1)}>{t("Try again")}</button>
        </p>)}
        {hasAddonHits && <p className="mb-3 text-xs text-muted">{t("RD+ availability is reported by the add-on and can change.")}</p>}
        {remote.data && !remote.data.pending && !remote.data.errors.length && !extra?.length &&
          <p className="mb-3 text-xs text-muted">{t("No matching Stremio sources.")}</p>}
        {!sourcesBusy && debrid && rd.enabled && (
          <div className="mb-4 text-xs leading-relaxed text-muted" role="status">
            {rd.error ? (
              <>{rd.error} <button type="button" className="ml-1 text-accent" onClick={rd.retry}>{t("Try again")}</button></>
            ) : rd.loading ? t("Checking RD+ with {name}…", { name: providerName(debrid.provider) })
              : tn(streams?.filter(rd.cached).length ?? 0,
                "RD+ · {name} reports {n} cached source. Availability can change.",
                "RD+ · {name} reports {n} cached sources. Availability can change.",
                { name: providerName(debrid.provider) })}
          </div>
        )}
        {!sourcesBusy && !hasAddonHits && debrid?.provider === "off" && streams?.some((s) => s.kind === "torrent" && s.url.startsWith("magnet:?")) && (
          <p className="mb-4 text-xs text-muted">{t("Enable RD+ in Settings → Streams → Real-Debrid to see reported cache hits.")}</p>
        )}

        {castFilter && !sourcesBusy && !!streams?.length && (
          <>
            <p className="mb-4 text-xs leading-relaxed text-muted">
              {t("Likely matches based on file type and codec labels. Playback depends on your Chromecast model.")}{" "}
              {t("For other formats, choose All and use Automatic in the Cast dialog.")}
            </p>
            {!rdFilter && checkable.length > 0 && (
              <TorrentFormatCheck
                key={streamItemId}
                streams={checkable}
                episode={selectedVideo}
                onFile={(source, filename) => {
                  if (source.addonId) remote.update(source, withTorrentFile(source, filename));
                  else setPrimary((current) => current?.streams ? { ...current,
                    streams: current.streams.map((s) => s === source ? withTorrentFile(s, filename) : s) } : current);
                }}
              />
            )}
          </>
        )}

        {sourcesBusy && (
          <div className="flex items-center gap-3 rounded-2xl border border-line bg-surface p-6 text-sm text-muted" role="status">
            <LoaderCircle size={18} className="animate-spin text-accent" aria-hidden />
            {t("Looking up sources…")}
          </div>
        )}

        {!sourcesBusy && streamsError && (
          <ErrorState error={streamsError} onRetry={() => setRun((n) => n + 1)} />
        )}

        {!sourcesBusy && !streamsError && !remote.data?.pending && streams && streams.length === 0 && (
          <EmptyState icon={TriangleAlert} title={t("No playable sources")}
            action={<Button icon={RefreshCw} onClick={() => setRun((n) => n + 1)}>{t("Try again")}</Button>}>
            {item.type === "series" && selectedVideo
              ? t("The add-on found no BitTorrent or HTTPS source for this episode.")
              : t("The add-on found no BitTorrent or HTTPS source for this film.")}
          </EmptyState>
        )}

        {!sourcesBusy && !recovery && mismatches.length > 0 && (
          <div className="mb-3 rounded-xl border border-line p-3 text-xs text-muted">
            <p>{t("Skipped files marked as a different episode")}</p>
            {mismatches.slice(0, 5).map((s, i) => <p key={i} className="truncate">{s.filename}</p>)}
          </div>
        )}
        {!sourcesBusy && !streamsError && streams && streams.length > 0 && filteredStreams.length === 0 && (!mismatches.length || recovery) && !(recovery && remote.data?.pending) && !(rdFilter && (rd.loading || rd.error)) && (
          <EmptyState
            icon={TriangleAlert}
            title={rdFilter ? t("No RD+ matches for this filter") : castFilter ? t("No likely Chromecast matches") : t("No {quality} source for this title", { quality: quality ?? "" })}
            action={recovery ? undefined : (
              <Button icon={RefreshCw} onClick={showAll}>{t("Show all qualities")}</Button>
            )}
          >
            {rdFilter ? t("A missing report does not mean the torrent is unavailable.") : castFilter
              ? t("Look for an MP4 file with H.264 video and AAC audio, or a WebM file.")
              : t("Pick another quality, or show every source that exists for this title.")}
          </EmptyState>
        )}

        {!sourcesBusy && !streamsError && filteredStreams.length > 0 && (
          <SourceList key={JSON.stringify([location, quality, rdFilter, order])} streams={filteredStreams}>
            {(stream, index) => {
              const cached = cachedSource(stream);
              const verified = !!verifiedKey && verifiedKey === cloudSourceKey(stream);
              const busy = starting?.url === stream.url && !starting.viaDebrid;
              const cloudBusy = starting?.url === stream.url && starting.viaDebrid;
              const selected = !!bookmark && sameSource(bookmark, stream);
              const saveLabel = selected
                ? t("Remove {name} from library", { name: stream.filename })
                : t("Save {name} to library", { name: stream.filename });
              return (
                <li
                  key={`${stream.url}-${index}`}
                  className="flex flex-col gap-4 rounded-2xl border border-line bg-surface p-4 sm:flex-row sm:items-center sm:justify-between"
                >
                  <div className="flex min-w-0 items-start gap-3">
                    <span
                      className={clsx(
                        "flex size-10 shrink-0 items-center justify-center rounded-xl",
                        stream.kind === "torrent" ? "bg-accent-soft text-accent" : "bg-surface-2 text-muted",
                      )}
                    >
                      {stream.kind === "torrent" ? <Wifi size={18} aria-hidden /> : <Link2 size={18} aria-hidden />}
                    </span>
                    <div className="min-w-0">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="text-sm font-semibold">{stream.kind === "torrent" && !stream.addonId ? t("BitTorrent") : stream.sourceLabel}</span>
                        {(cached || verified) && <span className={clsx("rounded-full px-2 py-0.5 text-xs font-semibold",
                          verified ? "bg-emerald-400/15 text-emerald-400" : "bg-surface-2 text-muted")}>
                          {verified ? t("RD+ · Verified") : t("RD+ · Reported")}
                        </span>}
                        {stream.quality && (
                          <span className="rounded-full bg-accent-soft px-2 py-0.5 text-[11px] font-semibold text-accent">{stream.quality}</span>
                        )}
                        {stream.container && (
                          <span className="rounded bg-surface-2 px-1.5 py-px text-[10px] font-medium tracking-wide text-muted uppercase">{stream.container}</span>
                        )}
                        {stream.size && <span className="text-xs text-muted">{formatBytes(stream.size)}</span>}
                      </div>
                      {index === 0 && <p className="mt-1 text-xs text-accent">
                        {t("Suggested")} · {recommendation(stream, order, !!cached, ranking)}
                      </p>}
                      <div className="mt-1 truncate text-sm text-fg/90" title={stream.filename}>
                        {stream.filename}
                      </div>
                      <SourceEvidence stream={stream} verified={verified}
                        report={stream.stremio?.cached ? stream.sourceLabel : cached && debrid ? providerName(debrid.provider) : undefined} />
                      <div className="mt-1 flex items-center gap-1.5 text-xs text-faint">
                        {stream.kind === "torrent" ? (
                          <>
                            <Clock size={12} aria-hidden />
                            {rdFilter ? "Real-Debrid" : t("Peer-to-peer; the first seconds may buffer while pieces arrive.")}
                          </>
                        ) : (
                          <>
                            <Link2 size={12} aria-hidden />
                            {stream.stremio?.cached ? "Real-Debrid" : /^https?:\/\/archive\.org\//i.test(stream.url)
                              ? t("Direct HTTPS from the Internet Archive.")
                              : t("Direct link from {host}.", { host: stream.sourceLabel })}
                          </>
                        )}
                      </div>
                    </div>
                  </div>
                  <div className="flex shrink-0 flex-col gap-2">
                    {following && queueSupported(stream) && (
                      <Button disabled={saving} icon={Download} onClick={() => void enqueueFollowing(stream)}>
                        {t("Queue next episodes")} · {stream.kind === "torrent" ? "BitTorrent" : "HTTPS"}
                      </Button>
                    )}
                    {following && queueSupported(stream) && !stream.addonId && provider === "org.kinora.open-streams" && (
                      <Button disabled={saving} onClick={() => void enqueueFollowing(stream, true)}>
                        {t("Keep the next {n} episodes available", { n: queueLength })}
                        {stream.size ? " · ≈ " + formatBytes(stream.size * Number(queueLength)) : ""}
                      </Button>
                    )}
                    <div className={clsx("flex items-center gap-2", stream.stremio?.cached && "flex-wrap")}>
                      <Button
                        icon={selected ? BookmarkCheck : Bookmark}
                        aria-label={saveLabel}
                        title={saveLabel}
                        aria-pressed={selected}
                        disabled={saving}
                        className={clsx("h-10 flex-1 border border-line", selected && "text-accent")}
                        onClick={() => void toggleSave(stream, selected)}
                      >
                        {selected ? t("Saved") : t("Save")}
                      </Button>
                      {!rdFilter && !copy && canDownload(stream.kind, stream.url) && (
                        <IconButton icon={Download} label={t("Download {name}", { name: stream.filename })}
                          disabled={saving} className="size-10 border border-line text-fg" onClick={() => void download(stream)} />
                      )}
                      {(!rdFilter || stream.stremio?.cached) && (
                        <Button
                          variant={stream.stremio?.cached || (stream.kind === "torrent" && index === 0 && !cached) ? "primary" : "secondary"}
                          icon={busy ? LoaderCircle : Play}
                          disabled={starting !== null}
                          onClick={() => void play(stream)}
                          aria-label={stream.stremio?.cached ? t("Play {name} via Real-Debrid", { name: stream.filename }) : t("Play {name}", { name: stream.filename })}
                          className="h-10 flex-1"
                        >
                          {busy ? t("Starting…") : stream.stremio?.cached ? t("Play via Real-Debrid") : t("Play")}
                        </Button>
                      )}
                    </div>
                    {debrid && stream.kind === "torrent" && stream.url.startsWith("magnet:?") && (
                      <Button icon={cloudBusy ? LoaderCircle : Play} variant={cached ? "primary" : "secondary"} className={cached ? "w-full" : "w-full text-accent!"} disabled={starting !== null}
                        aria-label={t("Play {name} via Real-Debrid", { name: stream.filename })}
                        onClick={() => void play(stream, true)}>
                        {cloudBusy ? t("Preparing…") : t("Play via Real-Debrid")}
                      </Button>
                    )}
                  </div>
                </li>
              );
            }}
          </SourceList>
        )}
      </section>
    </>
  );
}

// Apply filters and promote a saved source before paging. Add-on responses can
// contain hundreds of results, each with several buttons and icons.
const SOURCE_PAGE = 16;

function SourceList({ streams, children }: {
  streams: AddonStream[];
  children: (stream: AddonStream, index: number) => React.ReactNode;
}) {
  const [shown, setShown] = useState(SOURCE_PAGE);
  const more = useCallback(() => setShown((n) => n + SOURCE_PAGE), []);
  return (
    <>
      <ul className="space-y-3">
        {streams.slice(0, shown).map(children)}
      </ul>
      {shown < streams.length && (
        <MorePages shown={shown} total={streams.length} loading={false} onMore={more} />
      )}
    </>
  );
}
