import { useLanguageOptions } from "@/components/SubtitleLanguages";
import { Dialog } from "@/components/Dialog";
// Streams: browse the catalogs of Open Streams, public-domain and openly
// licensed films and series from the Internet Archive, pick an episode and a
// quality, and play over BitTorrent or HTTPS. Open Streams comes with Kinora
// and runs inside it once installed here; an add-on on the network works too.

import { browsePage, browseSources, kidsByAudio, mergeTitles, type KidsAudio, type BrowseKind, type BrowseSort, type BrowseSource } from "@/services/streamBrowse";
import { matchingAudio } from "@/services/episodeAudio";
import { playingTracks, preferredAudio } from "@/services/seriesTracks";
import { consumeQuickPlay } from "@/services/streamLibrary";
import { nextEpisode } from "@/services/streamEpisodes";
import { downloadTracks, queueFollowing, saveOfflineTracks } from "@/services/offlineEpisodes";
import { episodeRank, languageRank, orderedSources, recommendation, savedOrder, saveOrder, type SourceOrder } from "@/services/sourceOrder";
import { useSettings } from "@/stores/settings";
import { QueueToggle } from "@/components/ProfileQueue";
import { VersionPicker } from "@/components/VersionPicker";
import { SaveStreamTitle } from "@/components/StreamTitles";
import { StreamWatch, useStreamProgress } from "@/components/StreamWatch";
import { videoIdFor } from "@/services/stremio";
import { useStremioSources } from "@/hooks/useStremioSources";
import type { StremioAddon } from "@/types/api";
import { useRDPlus } from "@/components/RDPlus";
import { providerName } from "@/services/rdPlus";
import { RealDebrid, type DebridConnection } from "@/components/RealDebrid";
import { useBack } from "@/lib/back";
import { formatTime } from "@/lib/format";
import { parseStreamTitle, streamLocation, type CloudFailure, type StreamResume } from "@/services/streamResume";
import { useStreamSearch } from "@/hooks/useStreamSearch";
import { StreamSearchResults } from "@/components/StreamSearchResults";
import { MorePages } from "@/components/MorePages";
import { StreamGrid } from "@/components/StreamGrid";
import { StreamPoster } from "@/components/StreamPoster";
import { useDownloads } from "@/hooks/useDownloads";
import { useLoad } from "@/hooks/useLoad";
import { isAndroid, isTv } from "@/lib/device";
import { isActive, playCatalogueStream, usePlayer } from "@/stores/player";
import { canDownload, cloudSourceKey, permanentSource, sameSource, UnavailableCloudSource } from "@/services/savedStreams";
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
  Baby,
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
import { t, tn } from "@/i18n";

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
      ) : busy && !manifest ? (
        <div className="flex items-center gap-3 text-sm text-muted" role="status">
          <LoaderCircle size={18} className="animate-spin text-accent" aria-hidden />
          {checked ? t("Looking for the add-on at {url}…", { url: baseUrl }) : t("Loading…")}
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

// A focused editor can open Android TV's keyboard even if focus came
// from an arrow key. Only mount the editor in response to OK or a click.
function StreamSearch({ label, value, onChange, className, onBack }: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  className: string;
  onBack?: () => void;
}) {
  const [mode, setMode] = useState<"browse" | "edit" | "return">("browse");
  const editing = mode === "edit";
  useBack(editing || !!onBack, () => {
    if (editing) setMode("return");
    else onBack?.();
  });
  useEffect(() => {
    if (!editing) return;
    // The IME usually consumes Back before the activity receives it.
    const closed = () => setMode("return");
    window.addEventListener("kinora:keyboard-hidden", closed);
    return () => window.removeEventListener("kinora:keyboard-hidden", closed);
  }, [editing]);

  if (isTv() && !editing) {
    return (
      <button type="button" aria-label={label} autoFocus={mode === "return"}
        className={clsx("truncate rounded-lg border border-line bg-surface-2 text-left text-sm",
          value ? "text-fg" : "text-faint", className)}
        onClick={() => setMode("edit")}
        onKeyDown={(event) => {
          if (event.key !== "Enter") return;
          event.preventDefault();
          event.stopPropagation();
          if (!event.repeat) setMode("edit");
        }}>
        {value || label}
      </button>
    );
  }
  return (
    <TextInput type="search" aria-label={label} placeholder={label} className={className}
      value={value} onChange={(event) => onChange(event.target.value)}
      autoFocus={editing} onBlur={editing ? () => setMode("browse") : undefined}
      onKeyDown={(event) => {
        if (!editing || event.nativeEvent.isComposing || !["Enter", "Escape"].includes(event.key)) return;
        event.preventDefault();
        if (!event.repeat) setMode("return");
      }} />
  );
}

export function StreamsPage() {
  const route = useLocation();
  const navigate = useNavigate();
  const linked = route.state?.streamTitle as LibraryStream | undefined;
  const link = linked && parseStreamTitle(linked.location);
  const [resume, setResume] = useState<StreamResume | null>(() => route.state?.resume ?? null);
  const initialSearch = resume?.previous ? resume.title : "";
  const origin = useRef<{ main: HTMLElement; top: number; button: HTMLButtonElement } | null>(null);
  const [addons, setAddons] = useState<StremioAddon[]>([]);
  const [debrid, setDebrid] = useState<DebridConnection>(null);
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
  const kind = separate || tab === "kids" ? tab : "all";
  const [kidsAudio, setKidsAudio] = useState<KidsAudio>("sv");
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
  const kids = !activeCustomCatalog && kind === "kids";
  const anime = !activeCustomCatalog && kind === "anime";
  const merged = !activeCustomCatalog && kind === "all";
  const sources = useMemo<BrowseSource[]>(() => {
    if (!manifest) return [];
    if (activeCustomCatalog) return [{ catalog: activeCustomCatalog }];
    return browseSources(manifest, plugin?.info.id, kind, sort);
  }, [manifest, plugin, activeCustomCatalog, kind, sort]);
  const options = sources.filter((s) => !s.animeOnly).map(({ catalog }) => catalog.extra?.find(e => e.name === "genre")?.options ?? []);
  const genres = anime || kids ? [] : (options[0] ?? []).filter((name) => options.every((list) => list.includes(name)));
  const activeGenre = !activeCustomCatalog && genres.includes(genre) ? genre : "";
  // The supplemental anime feeds cannot also filter by another genre.
  const catalogs = useMemo(() => activeGenre ? sources.filter((s) => !s.animeOnly) : sources, [sources, activeGenre]);
  // A text search can silently drop a provider's genre restriction.
  const search = anime || kids ? "" : debounced;
  const filtered = (anime || kids) && debounced
    ? titles.filter((m) => m.name.toLowerCase().includes(debounced.toLowerCase())) : titles;
  const metas = kids ? kidsByAudio(filtered, kidsAudio) : filtered;

  // Many Family feeds only reveal dubs on opening a title. Keep those
  // hints for this list without prefetching every episode or storing URLs.
  const learnAudio = useCallback((item: CatalogMeta, languages: KidsAudio[]) => {
    setTitles(previous => {
      const match = previous.find(t => t.id === item.id && t.type === item.type);
      if (!match || languages.every(lang => match.audioLanguages?.includes(lang))) return previous;
      const audioLanguages = [...new Set([...(match.audioLanguages ?? []), ...languages])];
      return previous.map(t => t === match ? { ...t, audioLanguages } : t);
    });
  }, []);

  const combined = !!manifest && !activeCustomCatalog && !!allQuery.trim();
  const openTitle = (item: CatalogMeta, button: HTMLButtonElement) => {
    const main = button.closest("main");
    if (main) origin.current = { main, top: main.scrollTop, button };
    if (!resume?.previous || item.type !== (resume.episode ? "series" : "movie")) setResume(null);
    setSelected(item);
  };

  const closeDetail = () => {
    if (linked) { navigate(-1); return; }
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

  const chooseKind = (next: BrowseKind) => {
    setAllQuery("");
    if (next === kind) return;
    setResume(null);
    resetBrowse();
    setTab(next === "all" ? "movie" : next);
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
  const kidsTab = { value: "kids", label: t("Kids"), icon: Baby } as const;
  const tabs = separate ? [
    { value: "movie", label: t("Movies"), icon: Film },
    { value: "series", label: t("TV Shows"), icon: Tv },
    { value: "anime", label: t("Anime"), icon: Sparkles },
    kidsTab,
  ] as const : [{ value: "all", label: t("All"), icon: Film }, kidsTab] as const;
  const searchLabel = merged ? t("Search movies, TV shows and anime") : t("Search movies and TV shows");
  const tabSearch = activeCustomCatalog ? t("Search this page") : kids ? t("Filter kids’ titles") : anime ? t("Filter loaded anime") : kind === "series" ? t("Search series") : t("Search films");
  const searching = catalogLoading && !catalogError;

  return (
    <>
      <PageHeader
        title={t("Streams")}
        actions={<RealDebrid onConnection={setDebrid} onAddons={setAddons} />}
        subtitle={t("Public-domain and openly licensed films and series from the Internet Archive, streamed over BitTorrent or HTTPS.")}
      />

      {selected && manifest && (
        <StreamDetail
          key={selected.id}
          baseUrl={baseUrl}
          item={selected}
          onAudio={learnAudio}
          spokenLanguage={kids && !combined ? kidsAudio : undefined}
          pluginId={plugin?.info.id ?? null}
          provider={manifest.id}
          debrid={debrid}
          addons={addons}
          resume={resume}
          fromLibrary={linked}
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
              <StreamSearch label={searchLabel} value={allQuery} onChange={setAllQuery}
                onBack={combined && !selected ? () => setAllQuery("") : undefined}
                className="h-12 w-full rounded-xl pl-11 pr-12 [&::-webkit-search-cancel-button]:hidden" />
              {allQuery && <IconButton icon={X} label={t("Clear search")} onClick={() => setAllQuery("")}
                className="absolute top-1/2 right-1.5 -translate-y-1/2" />}
            </div>
          )}

          {manifest && !activeCustomCatalog && (
            <div className="mb-7 flex flex-wrap items-center justify-between gap-3">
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

              {!combined && kids && ready && <label className="flex items-center gap-2 text-sm text-muted">
                {t("Spoken language")}
                <Select<KidsAudio> label={t("Spoken language")} value={kidsAudio} onChange={setKidsAudio}
                  options={[{ value: "sv", label: t("Swedish") }, { value: "en", label: t("English") }]} />
              </label>}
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

              {!combined && !anime && !kids && <div role="group" aria-label={t("Sort by")} className="inline-flex rounded-xl bg-surface-2 p-1">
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
              title={kids ? t("No kids’ catalog in this add-on") : anime ? t("No anime catalog in this add-on") : kind === "series" ? t("No series in this add-on") : t("No films in this add-on")}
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
                  <StreamSearch label={tabSearch} value={query} onChange={setQuery}
                    className="h-10 w-full pl-9"
                  />
                </label>}
                <p className="text-xs leading-relaxed text-muted">
                  {activeCustomCatalog
                    ? t("Sources come from {name}. Check its terms before watching.", { name: activeCustomCatalog.name })
                    : kids ? t("Family films and shows. Titles and sources with matching audio come first. Some sources do not list languages.")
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
                  title={anime || merged || kids ? t("Nothing found") : debounced ? t("No films found") : kind === "series" ? t("No series in the catalog") : t("No films in the catalog")}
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
                <StreamGrid metas={metas} onOpen={openTitle} showAudio={kids}
                  label={kids ? t("Kids") : anime ? t("Anime") : merged ? t("Movies, TV shows and anime") : t("Open films")} />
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
  onAudio,
  spokenLanguage,
  baseUrl,
  item,
  pluginId,
  provider,
  debrid,
  addons,
  fromLibrary,
  resume,
  onBack,
}: {
  baseUrl: string;
  item: CatalogMeta;
  onAudio: (item: CatalogMeta, languages: KidsAudio[]) => void;
  spokenLanguage?: KidsAudio;
  pluginId?: string | null;
  provider: string;
  debrid: DebridConnection;
  addons: StremioAddon[];
  fromLibrary?: LibraryStream;
  resume: StreamResume | null;
  onBack: () => void;
}) {
  const navigate = useNavigate();
  const [meta, setMeta] = useState<AddonMeta | null>(null);
  const [videos, setVideos] = useState<SeriesVideo[]>([]);
  const [videoId, setVideoId] = useState<string | null>(null);
  const [metaLoading, setMetaLoading] = useState(true);
  const [metaError, setMetaError] = useState<Error | null>(null);
  const [primary, setStreams] = useState<AddonStream[] | null>(null);
  const [primaryLoading, setStreamsLoading] = useState(item.type !== "series");
  const [primaryError, setStreamsError] = useState<Error | null>(null);
  const [quality, setQuality] = useState<string | null>(null);
  const [starting, setStarting] = useState<{ url: string; viaDebrid: boolean } | null>(null);
  const [run, setRun] = useState(0);

  const [delayedStart, setDelayedStart] = useState<typeof starting>(null);
  useEffect(() => {
    if (!starting) return;
    const timeout = setTimeout(() => setDelayedStart(starting), 3000);
    return () => clearTimeout(timeout);
  }, [starting]);

  const titleLocation = streamLocation(provider, item, null);
  const progress = useStreamProgress(titleLocation);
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
        const list = [...(details.videos ?? [])].sort(episodeOrder);
        setVideos(list);
        if (item.type === "series") {
          const { snapshot } = usePlayer.getState();
          const playing = isActive(snapshot) ? snapshot.location : null;
          const suggested = fromLibrary?.episode;
          const watched = new Set(fromLibrary?.watchedWithoutCatalogue);
          const preferred = wanted
            ? list.find((v) => v.season === wanted.season && v.episode === wanted.episode)
            : (fromLibrary?.quick && suggested && list.find((v) => v.season === suggested.season && v.episode === suggested.episode))
              || (playing && list.find((v) => playing === streamLocation(provider, item, v)))
              || (suggested && list.find((v) => v.season === suggested.season && v.episode === suggested.episode))
              || (watched.size > 0 && list.find((v) => !watched.has(streamLocation(provider, item, v))))
              || list[0];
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
  }, [baseUrl, item, provider, run, wanted, fromLibrary]);

  const streamItemId = item.type === "series" ? videoId : item.id;

  useEffect(() => {
    if (!streamItemId) {
      setStreams(null);
      setStreamsLoading(false);
      setStreamsError(null);
      return;
    }
    const controller = new AbortController();
    setStreams(null);
    setStreamsLoading(true);
    setStreamsError(null);
    fetchAddonStreams(baseUrl, item.type, streamItemId, controller.signal)
      .then((found) => {
        if (controller.signal.aborted) return;
        setStreams(found.streams);
      })
      .catch((e) => {
        if (controller.signal.aborted) return;
        setStreams(null);
        setStreamsError(e as Error);
      })
      .finally(() => {
        if (!controller.signal.aborted) setStreamsLoading(false);
      });
    return () => controller.abort();
  }, [baseUrl, item.type, streamItemId, run]);

  const selectedVideo = videos.find((v) => v.id === videoId) ?? null;
  const imdbVideo = videoIdFor(item, meta, selectedVideo);
  const location = streamLocation(provider, item, selectedVideo);
  const [failed, setFailed] = useState<CloudFailure[]>(resume?.cloudFailure ? [resume.cloudFailure] : []);
  const excluded = useMemo(() => new Set(failed.filter((f) => f.location === location).map((f) => f.key)),
    [failed, location]);
  const recovery = excluded.size > 0;
  const [retry, setRetry] = useState(0);
  const remote = useStremioSources(addons, item.type, imdbVideo, run + (recovery ? retry + 1 : 0));
  const extra = remote.data?.streams;
  const streams = useMemo(() => extra?.length
    ? [...extra.filter((s) => s.stremio?.cached), ...(primary ?? []), ...extra.filter((s) => !s.stremio?.cached)]
    : primary, [primary, extra]);
  useEffect(() => {
    if (!spokenLanguage || !streams?.length) return;
    const languages = (["sv", "en"] as const).filter(lang =>
      streams.some(stream => episodeRank(stream, selectedVideo) >= 0 && languageRank(stream, lang) === 2));
    if (languages.length) onAudio(item, languages);
  }, [streams, spokenLanguage, selectedVideo, item, onAudio]);
  // For a file already open, inspect real main tracks as well. This also
  // covers titles whose providers never advertise audio in their listings.
  useEffect(() => {
    if (!spokenLanguage || !streamItemId) return;
    const inspect = ({ snapshot }: ReturnType<typeof usePlayer.getState>) => {
      if (!snapshot || snapshot.idle || snapshot.location !== location) return;
      const languages = (["sv", "en"] as const).filter(lang => matchingAudio(snapshot, lang));
      if (languages.length) onAudio(item, languages);
    };
    inspect(usePlayer.getState());
    return usePlayer.subscribe((next, prev) => {
      if (next.snapshot?.tracks !== prev.snapshot?.tracks) inspect(next);
    });
  }, [spokenLanguage, streamItemId, location, item, onAudio]);
  const streamsLoading = primaryLoading && !extra?.length;
  const streamsError = extra?.length ? null : primaryError;
  const resuming = resume && (!wanted || (selectedVideo?.season === wanted.season && selectedVideo.episode === wanted.episode));
  useEffect(() => {
    if (resuming && !metaLoading && !streamsLoading && !scrolled.current) {
      scrolled.current = true;
      sources.current?.scrollIntoView?.({ block: "start" });
    }
  }, [resuming, metaLoading, streamsLoading]);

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
  const rd = useRDPlus(streams, rdConnection);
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
  const cachedSource = (s: AddonStream) => s.stremio?.cached || rd.cached(s);
  const byQuality = castFilter ? castSources : (streams ?? []).filter((s) => !quality || s.quality === quality);
  const candidates = rdFilter ? byQuality.filter(cachedSource) : byQuality;
  const language = useSettings((s) => s.settings?.playback.audio_languages[0]);
  const ranking = { episode: selectedVideo, language: spokenLanguage ?? preferredAudio(location, 1)?.language ?? language };
  const mismatches = candidates.filter((s) => episodeRank(s, selectedVideo) < 0);
  const filteredStreams = orderedSources(recovery ? candidates.filter((s) => {
    const key = cloudSourceKey(s);
    return !key || !excluded.has(key);
  }) : candidates, order, cachedSource, ranking);

  const title = meta?.name ?? item.name;
  const description = meta?.description ?? item.description;
  const poster = meta?.poster ?? item.poster;
  const fullTitle = selectedVideo ? `${title} · ${episodeCode(selectedVideo.season, selectedVideo.episode)} · ${selectedVideo.title}` : title;
  const year = Number((meta?.releaseInfo ?? item.releaseInfo)?.match(/\d{4}/)?.[0]) || null;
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
    const tracks = downloadTracks(location, active);
    if (!active && spokenLanguage) tracks.audio = { language: spokenLanguage, role: "main", forced: false, sdh: false };
    return tracks;
  }
  const [saving, setSaving] = useState(false);
  const [savedRevision, setSavedRevision] = useState(0);
  const saved = useLoad(() => streamItemId ? backend.savedStreams(location) : Promise.resolve([]), [location, streamItemId, savedRevision]);
  const verifiedKey = usePlayer((p) => p.snapshot?.location === location && !p.snapshot.idle
    && p.snapshot.hasVideo && !p.snapshot.checkingResume && !p.snapshot.resumeReview
    && !p.snapshot.buffering && !p.cloudFailure ? p.playingCloudKey : undefined);
  const bookmark = saved.data?.find((row) => row.location === location);
  // A renewed signed URL may now be far down the provider's source list.
  if (resuming && bookmark) {
    const index = filteredStreams.findIndex((stream) => sameSource(bookmark, stream));
    if (index > 0) filteredStreams.unshift(...filteredStreams.splice(index, 1));
  }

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

  const play = async (stream: AddonStream, viaDebrid = false) => {
    const previous = usePlayer.getState().snapshot;
    const request = new AbortController();
    playOrigin.current = document.activeElement as HTMLElement | null;
    opening.current?.abort();
    opening.current = request;
    setStarting({ url: stream.url, viaDebrid });
    try {
      const result = await playCatalogueStream({
        spokenLanguage, location, title: fullTitle, year, images: [selectedVideo?.thumbnail, meta?.background, item.background, meta?.poster, item.poster],
        kind: stream.kind, quality: stream.quality, container: stream.container, codecs: stream.codecs,
        stremio: stream.stremio, addonId: stream.addonId,
        viaDebrid, baseUrl, meta: meta ?? undefined, filename: stream.filename, source: stream.url, torrent: (!!pluginId || !!stream.addonId) && stream.kind === "torrent",
      }, request.signal, resuming ? resume?.previous : undefined);
      if (result) remember();
      if (!result || request.signal.aborted) return;
      // AppLayout already opens new videos on Android. Pushing twice makes
      // Back land on another player instead of the saved episode list.
      const current = usePlayer.getState().snapshot;
      const alreadyPlaying = isActive(previous) && previous.hasVideo && previous.location === location;
      if (isAndroid() && !alreadyPlaying && isActive(current) && current.hasVideo && current.location === location) return;
      navigate("/player");
    } catch (e) {
      if (!request.signal.aborted && e instanceof UnavailableCloudSource) {
        setFailed((old) => [...old, e.failure]);
        setQuality(null);
        setRetry((n) => n + 1);
        sources.current?.scrollIntoView?.({ block: "start" });
      } else if (!request.signal.aborted) toast.error(errorText(e));
    } finally {
      if (opening.current === request) {
        opening.current = null;
        setStarting(null);
      }
    }
  };

  const licenseUrl = meta?.["x-kinora"]?.licenseUrl;
  const quick = useRef(!!fromLibrary?.quick);
  useEffect(() => {
    if (!quick.current || !selectedVideo || (!streams && !primaryError) || starting || !saved.data) return;
    if (fromLibrary?.episode && (fromLibrary.episode.season !== selectedVideo.season || fromLibrary.episode.episode !== selectedVideo.episode)) return;
    // Do not block a usable source on unrelated providers. Give a saved
    // selection priority while the provider that could supply it is pending.
    const pending = primaryLoading || remote.data?.pending || (remote.supported && imdbVideo && !remote.data) || rd.loading;
    const usable = filteredStreams.filter((s) => s.kind === "direct" || cachedSource(s));
    const preferred = bookmark && usable.find((s) => sameSource(bookmark, s));
    if (pending && (!usable.length || (bookmark && !preferred))) return;
    const recommended = preferred || usable[0];
    quick.current = false;
    if (!consumeQuickPlay(fromLibrary)) return;
    // Never start peer traffic just because a previous cloud hit expired.
    if (recommended) void play(recommended, recommended.kind === "torrent");
    else {
      sources.current?.scrollIntoView?.({ block: "start" });
      toast.info(t("Choose a torrent to start peer-to-peer playback."));
    }
  });

  const [queueLength, setQueueLength] = useState("3");
  const [queueAudio, setQueueAudio] = useState<string>(spokenLanguage ?? "");
  const [queueSubtitle, setQueueSubtitle] = useState("");
  const [editingQueue, setEditingQueue] = useState(false);
  const languages = useLanguageOptions();
  const queueOptions = [{ value: "", label: t("Use playback preferences") }, ...languages];
  const queueSupported = (s: AddonStream) => !rdFilter && !s.stremio && canDownload(s.kind, s.url)
    && (s.kind === "direct" || pluginId || s.addonId);
  const following = selectedVideo && nextEpisode(videos, selectedVideo);
  const queueAbort = useRef<AbortController | null>(null);
  useEffect(() => () => {
    queueAbort.current?.abort();
    queueAbort.current = null;
    setSaving(false);
  }, [location]);
  const enqueueFollowing = async (stream: AddonStream) => {
    if (!selectedVideo || !meta) return;
    const controller = new AbortController();
    queueAbort.current = controller;
    setSaving(true);
    try {
      const tracks = tracksForCopy();
      if (queueAudio) tracks.audio = { language: queueAudio, forced: false, sdh: false };
      if (queueSubtitle) tracks.subtitle = queueSubtitle === "off" ? null
        : { language: queueSubtitle, forced: false, sdh: false };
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
        {delayedStart === starting && <Button variant="primary" onClick={() => {
          cancelStart();
          sources.current?.scrollIntoView?.({ block: "start" });
        }}>{t("Choose another source")}</Button>}
        <Button autoFocus onClick={cancelStart}>{t("Cancel")}</Button>
      </Dialog>}
      <button
        type="button"
        autoFocus={isTv()}
        onClick={onBack}
        className="mb-6 inline-flex min-h-11 items-center gap-2 rounded-lg text-sm font-medium text-muted transition-colors hover:text-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
      >
        <ArrowLeft size={16} aria-hidden />
        {fromLibrary ? t("Back") : spokenLanguage ? t("Back to Kids") : t("Back to films")}
      </button>

      <div className="mb-8 grid gap-6 md:grid-cols-[210px_minmax(0,1fr)]">
        <StreamPoster src={poster} title={title} className="shadow-card ring-1 ring-line" />
        <div className="min-w-0">
          <h2 className="font-display text-2xl font-semibold tracking-tight">{title}</h2>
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
          <div className="flex flex-wrap items-baseline gap-x-4 gap-y-2">
            <SaveStreamTitle item={{ location: titleLocation, title, year, poster: poster ?? null }} onSave={remember} />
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

      {item.type === "series" && !metaLoading && !metaError && videos.length === 0 && (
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
                    if (first) setVideoId(first.id);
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
                  onClick={() => setVideoId(v.id)}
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

      <section ref={sources} aria-label={t("Sources")} className="scroll-mt-4">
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
        {spokenLanguage && <p className="mb-3 text-sm text-muted">
          {t("Preferred audio · {language}", { language: spokenLanguage === "sv" ? t("Swedish") : t("English") })}
        </p>}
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
          <p className="mb-4 text-xs text-muted">{t("Enable RD+ in Real-Debrid to see reported cache hits.")}</p>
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
                  else setStreams((current) => current?.map((s) => s === source ? withTorrentFile(s, filename) : s) ?? null);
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
                        {(cached || verified) && <span className="rounded-full bg-emerald-400/15 px-2 py-0.5 text-xs font-semibold text-emerald-400">{verified ? t("RD+ · Verified") : t("RD+ · Reported")}</span>}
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
                      <div className="mt-1 flex items-center gap-1.5 text-xs text-faint">
                        {stream.kind === "torrent" ? (
                          <>
                            <Clock size={12} aria-hidden />
                            {rdFilter ? t("Reported cached on Real-Debrid") : t("Peer-to-peer; the first seconds may buffer while pieces arrive.")}
                          </>
                        ) : (
                          <>
                            <Link2 size={12} aria-hidden />
                            {stream.stremio?.cached ? t("Reported cached on Real-Debrid") : /^https?:\/\/archive\.org\//i.test(stream.url)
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
