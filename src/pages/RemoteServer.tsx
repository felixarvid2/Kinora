import { scanPairingImage } from "@/services/pairing";
import { ServerDevices } from "@/components/ServerDevices";
// Kinora servers this app is signed in to: the section on the Network page
// (add, sign in again, remove) and a page that browses a server's
// libraries and plays from it.

import { useEffect, useMemo, useState, type FormEvent } from "react";
import { Link, useNavigate, useParams, useSearchParams } from "react-router";
import { ChevronRight, Download, KeyRound, LibraryBig, Play, Plus, RotateCcw, Search, Server, Trash2, Tv } from "lucide-react";
import { Button, Chip, EmptyState, ErrorState, IconButton, PageHeader, Section, Select, TextInput } from "@/components/ui";
import { Dialog } from "@/components/Dialog";
import { MenuItem, MenuLabel, Popover } from "@/components/Popover";
import { Artwork, MediaRow, VirtualMediaGrid } from "@/components/Media";
import { FollowShow } from "@/components/FollowShow";
import { libraryShow } from "@/services/seriesCalendar";
import { useSettings } from "@/stores/settings";
import { backend } from "@/services/backend";
import { useLoad } from "@/hooks/useLoad";
import { toast } from "@/stores/toasts";
import { formatRuntime, isPlayable, subtitleOf } from "@/lib/items";
import { parseTrail } from "@/pages/Network";
import { formatTime } from "@/lib/format";
import { msg, t } from "@/i18n";
import type { ItemKind, ItemQuery, ItemSummary, LibraryKind, NowPlaying, RemoteLibrary, RemoteServer } from "@/types/api";

/** What a library shows at its top level. */
export function topKinds(kind: LibraryKind): ItemKind[] {
  if (kind === "tv" || kind === "anime") return ["show"];
  if (kind === "music") return ["album"];
  return ["movie", "video"];
}

/** The server's query for a library, a parent item or a search. */
export function remoteQuery(library: RemoteLibrary | null, parent: { id: number; kind: string } | null, search: string): ItemQuery {
  if (parent) return { parentId: parent.id, sort: parent.kind === "artist" ? "year" : "number", limit: 500 };
  const q: ItemQuery = { sort: "title", limit: 500 };
  if (library) {
    q.libraryId = library.id;
    q.kinds = topKinds(library.kind);
  }
  if (search.trim()) {
    q.search = search.trim();
    delete q.kinds;
  }
  return q;
}

/** Download choices: the original file, or a copy the server transcodes. */
export const DOWNLOAD_QUALITIES: { label: string; height: number | null; hint: string }[] = [
  { label: msg("Original file"), height: null, hint: msg("as on the server") },
  { label: "1080p", height: 1080, hint: "H.264" },
  { label: "720p", height: 720, hint: msg("H.264, smaller") },
  { label: "480p", height: 480, hint: msg("H.264, smallest") },
];

/** How a server's items are streamed: the original file, or a copy the
 * server transcodes on the fly (for slow networks or files this computer
 * cannot play). */
export const STREAM_QUALITIES: { value: string; label: string; height: number | null }[] = [
  { value: "original", label: msg("Original quality"), height: null },
  { value: "1080", label: msg("Stream at 1080p"), height: 1080 },
  { value: "720", label: msg("Stream at 720p"), height: 720 },
  { value: "480", label: msg("Stream at 480p"), height: 480 },
];

/** The streaming choice that matches a server's saved height (a height
 * set elsewhere shows as the nearest choice not above it). */
export const streamQualityOf = (server: Pick<RemoteServer, "streamMaxHeight">): string => {
  const h = server.streamMaxHeight;
  if (h == null) return "original";
  const fit = STREAM_QUALITIES.filter((q) => q.height != null && q.height <= h);
  return (fit[0] ?? STREAM_QUALITIES[STREAM_QUALITIES.length - 1]!).value;
};

/** One line for a device's playback: where it is and how it is served. */
export const describePlaying = (p: NowPlaying): string =>
  [
    p.durationMs
      ? t("{position} of {duration}", { position: formatTime(p.positionMs / 1000), duration: formatTime(p.durationMs / 1000) })
      : formatTime(p.positionMs / 1000),
    p.transcoding ? t("transcoding") : t("direct play"),
    p.client ?? t("unknown device"),
  ].join(" · ");

/** What the server's devices are playing, refreshed every 10 seconds; shown
 * to its administrators only. */
function NowPlayingSection({ id }: { id: number }) {
  const [playing, setPlaying] = useState<NowPlaying[] | null>(null);
  useEffect(() => {
    let live = true;
    const load = () =>
      backend
        .remoteNowPlaying(id)
        .then((p) => live && setPlaying(p))
        .catch(() => live && setPlaying(null));
    void load();
    const timer = window.setInterval(load, 10_000);
    return () => {
      live = false;
      window.clearInterval(timer);
    };
  }, [id]);
  if (!playing || playing.length === 0) return null;
  return (
    <Section title={t("Playing now")}>
      <ul aria-label={t("Playing now")} className="divide-y divide-line rounded-2xl border border-line bg-surface">
        {playing.map((p, i) => (
          <li key={`${p.user}-${p.itemId}-${i}`} className="flex items-center gap-3 px-4 py-3">
            <Play size={14} className="shrink-0 text-accent" aria-hidden />
            <div className="min-w-0 flex-1">
              <div className="truncate text-sm font-medium">
                {p.user} · {p.title}
              </div>
              <div className="truncate text-xs text-muted">{describePlaying(p)}</div>
            </div>
          </li>
        ))}
      </ul>
    </Section>
  );
}

/** An error that a new sign-in fixes. */
export const needsSignIn = (message: string | null): boolean => !!message && /sign in again/i.test(message);

/** A translated sentence with an element (a command, a name) in place of `{key}`. */
function around(text: string, key: string, element: React.ReactNode): React.ReactNode {
  const [before, after = ""] = text.split(`{${key}}`);
  return (
    <>
      {before}
      {element}
      {after}
    </>
  );
}

function Labelled({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <label className="block">
      <span className="text-sm font-medium">{label}</span>
      <div className="mt-1.5">{children}</div>
    </label>
  );
}

export function AddServerDialog({ open, onClose, onAdded }: { open: boolean; onClose: () => void; onAdded: (s: RemoteServer) => void }) {
  const [address, setAddress] = useState("");
  const [name, setName] = useState("");
  const [code, setCode] = useState("");
  const [pairing, setPairing] = useState(false);
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (open) {
      setAddress("");
      setName("");
      setPairing(false);
      setCode("");
      setUsername("");
      setPassword("");
      setError(null);
    }
  }, [open]);

  const valid = address.trim() !== "" && (pairing ? /^[A-Za-z0-9_-]{20}$/.test(code.trim()) : username.trim() !== "" && password !== "");
  const save = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!valid) return;
    setBusy(true);
    setError(null);
    try {
      const s = pairing ? await backend.pairServer(address.trim(), name.trim(), code.trim()) : await backend.addRemoteServer(name.trim(), address.trim(), username.trim(), password);
      toast.success(t("Signed in to {name}", { name: s.name }));
      onAdded(s);
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      open={open}
      title={t("Add a Kinora server")}
      onClose={onClose}
      footer={
        <Button variant="primary" onClick={() => void save()} disabled={!valid || busy}>
          {busy ? t("Signing in…") : t("Sign in")}
        </Button>
      }
    >
      <form className="space-y-4" onSubmit={(e) => void save(e)}>
        <Labelled label={t("Address")}>
          <TextInput aria-label={t("Server address")} value={address} onChange={(e) => setAddress(e.target.value)} placeholder="192.168.1.30:8686" className="w-full" autoFocus />
        </Labelled>
        <Labelled label={t("Name (optional)")}>
          <TextInput aria-label={t("Server name")} value={name} onChange={(e) => setName(e.target.value)} placeholder={t("Studio server")} className="w-full" />
        </Labelled>
        <Button type="button" onClick={() => { setPairing(!pairing); setPassword(""); setCode(""); setError(null); }}>
          {pairing ? t("Use password") : t("Use pairing code")}
        </Button>
        {pairing ? <div className="space-y-3">
          <Labelled label={t("Pairing code")}>
            <TextInput aria-label={t("Pairing code")} value={code} autoComplete="off" autoCapitalize="none" onChange={e => setCode(e.target.value)} className="w-full" />
          </Labelled>
          <Labelled label={t("Read QR image")}>
            <input type="file" className="block w-full text-sm" accept="image/png,image/jpeg,image/webp" onChange={async e => {
              const file = e.target.files?.[0];
              if (!file) return;
              e.target.value = "";
              setCode("");
              setError(null);
              try { setCode(await scanPairingImage(file)); }
              catch { setError(t("Could not read the pairing code. Enter it manually.")); }
            }} />
          </Labelled>
        </div> :
        <div className="grid gap-4 sm:grid-cols-2">
          <Labelled label={t("User name")}>
            <TextInput aria-label={t("User name")} value={username} onChange={(e) => setUsername(e.target.value)} autoComplete="username" className="w-full" />
          </Labelled>
          <Labelled label={t("Password")}>
            <TextInput aria-label={t("Password")} type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="current-password" className="w-full" />
          </Labelled>
        </div>}
        <button type="submit" hidden />
        {error && (
          <p role="alert" className="rounded-xl bg-danger/10 px-3 py-2 text-sm text-danger">
            {error}
          </p>
        )}
        <p className="text-xs leading-relaxed text-muted">
          {around(
            t(
              "Use an account made on the server with {command}. The password is used once to sign in and is not kept; the server's sign-in token is saved in your system keychain. Plain http:// sends it unencrypted, so use it only on a network you trust.",
            ),
            "command",
            <code>kinora-server add-user</code>,
          )}
        </p>
      </form>
    </Dialog>
  );
}

function SignInDialog({ server, onClose, onDone }: { server: RemoteServer | null; onClose: () => void; onDone: () => void }) {
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    setPassword("");
    setError(null);
  }, [server]);
  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!server || !password) return;
    setBusy(true);
    try {
      await backend.signInRemoteServer(server.id, password);
      toast.success(t("Signed in to {name}", { name: server.name }));
      onDone();
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      open={server !== null}
      title={server ? t("Sign in to {name}", { name: server.name }) : t("Sign in")}
      onClose={onClose}
      footer={
        <Button variant="primary" onClick={() => void submit()} disabled={!password || busy}>
          {busy ? t("Signing in…") : t("Sign in")}
        </Button>
      }
    >
      <form className="space-y-4" onSubmit={(e) => void submit(e)}>
        <p className="text-sm text-muted">
          {around(t("Password for {user} on {url}", { url: server?.url ?? "" }), "user", <strong className="text-fg">{server?.username}</strong>)}
        </p>
        <TextInput aria-label={t("Password")} type="password" value={password} onChange={(e) => setPassword(e.target.value)} className="w-full" autoFocus />
        <button type="submit" hidden />
        {error && (
          <p role="alert" className="text-sm text-danger">
            {error}
          </p>
        )}
      </form>
    </Dialog>
  );
}

/** The "Kinora servers" section of the Network page. */
export function RemoteServersSection() {
  const [devices,setDevices] = useState<RemoteServer | null>(null);
  const { data: servers, error, reload } = useLoad(backend.remoteServers, []);
  const load = () => void reload();
  const [adding, setAdding] = useState(false);
  const navigate = useNavigate();

  const remove = async (s: RemoteServer) => {
    if (!window.confirm(t("Sign out of “{name}” and remove it? Its token is deleted from the system keychain. Nothing on the server is touched.", { name: s.name }))) return;
    try {
      await backend.removeRemoteServer(s.id);
      toast.success(t("Removed {name}", { name: s.name }));
      load();
    } catch (e) {
      toast.error((e as Error).message);
    }
  };

  return (
    <Section
      title={t("Kinora servers")}
      action={
        <Button icon={Plus} onClick={() => setAdding(true)}>
          {t("Add server")}
        </Button>
      }
    >
      {error && <ErrorState error={error} onRetry={reload} />}
      {servers && servers.length === 0 ? (
        <EmptyState icon={Tv} title={t("Not signed in to any Kinora server")}>
          {around(
            t(
              "Sign in to a Kinora media server ({command}) on another computer to browse its libraries and play from it here. Where you stop is saved on the server, so any device can continue.",
            ),
            "command",
            <code>kinora-server</code>,
          )}
        </EmptyState>
      ) : (
        servers && <ul className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3" aria-label={t("Kinora servers")}>
          {servers.map((s) => (
            <li key={s.id} className="group flex items-center gap-3 rounded-2xl border border-line bg-surface p-4 hover:border-accent/60">
              <Link to={`/remote/${s.id}`} className="flex min-w-0 flex-1 items-center gap-3">
                <span className="accent-gradient flex size-10 shrink-0 items-center justify-center rounded-xl text-white">
                  <Tv size={18} aria-hidden />
                </span>
                <span className="min-w-0">
                  <span className="block truncate text-sm font-semibold">{s.name}</span>
                  <span className="block truncate text-xs text-muted">{s.url}</span>
                  <span className="mt-0.5 flex items-center gap-1 text-xs text-faint">
                    <span className="rounded bg-surface-2 px-1.5 py-px font-medium uppercase tracking-wide">Kinora</span>
                    <KeyRound size={11} aria-hidden className="ml-1" /> {s.username}
                  </span>
                </span>
              </Link>
              <IconButton icon={KeyRound} label={t("Devices and sync")} onClick={() => setDevices(s)} />
              <IconButton icon={Trash2} label={t("Remove {name}", { name: s.name })} onClick={() => void remove(s)} />
            </li>
          ))}
        </ul>
      )}
      {devices && <ServerDevices server={devices} close={() => setDevices(null)} />}
      <AddServerDialog
        open={adding}
        onClose={() => setAdding(false)}
        onAdded={(s) => {
          setAdding(false);
          load();
          navigate(`/remote/${s.id}`);
        }}
      />
    </Section>
  );
}

function ServerRow({ id, next, play }: { id: number; next: boolean; play: (item: ItemSummary) => void }) {
  // Older servers can lack these endpoints. Keep browsing available.
  const row = useLoad(() => backend.remoteResumeRow(id, next), [id, next]);
  if (!row.data?.length) return null;
  return (
    <Section title={next ? t("Next up") : t("Continue watching")}>
      <MediaRow items={row.data} shape="wide" onPlay={play} linkFor={(item) => `/remote/${id}?item=${item.id}`} />
    </Section>
  );
}

export function RemoteServerPage() {
  const id = Number(useParams().id);
  const [params, setParams] = useSearchParams();
  const libraryId = params.get("library") ? Number(params.get("library")) : null;
  const trail = parseTrail(params.get("trail"));
  const itemId = params.get("item") ? Number(params.get("item")) : null;
  const search = params.get("q") ?? "";
  const [searchText, setSearchText] = useState(search);
  const [server, setServer] = useState<RemoteServer | null>(null);
  const [libraries, setLibraries] = useState<RemoteLibrary[] | null>(null);
  const [items, setItems] = useState<ItemSummary[] | null>(null);
  // The server sends pages of at most 500 and no total: a full page means
  // there may be more.
  const [more, setMore] = useState(false);
  const [total, setTotal] = useState<number | null>(null);
  const [loadingMore, setLoadingMore] = useState(false);
  const [detail, setDetail] = useState<ItemSummary | null>(null);
  const hideSpoilers = useSettings(s => s.settings?.interface.hide_spoilers);
  const [error, setError] = useState<string | null>(null);
  const [signingIn, setSigningIn] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const navigate = useNavigate();

  const library = useMemo(() => libraries?.find((l) => l.id === libraryId) ?? libraries?.[0] ?? null, [libraries, libraryId]);
  const parentEntry = trail.length ? trail[trail.length - 1]! : null;
  const parent = parentEntry ? { id: Number(parentEntry[0].split(":")[0]), kind: parentEntry[0].split(":")[1] ?? "" } : null;

  useEffect(() => {
    let live = true;
    setError(null);
    void backend
      .remoteServers()
      .then((all) => live && setServer(all.find((s) => s.id === id) ?? null))
      .catch(() => undefined);
    backend
      .remoteLibraries(id)
      .then((l) => live && setLibraries(l))
      .catch((e: Error) => {
        if (!live) return;
        setLibraries([]);
        setError(e.message);
      });
    return () => {
      live = false;
    };
  }, [id, attempt]);

  useEffect(() => {
    if (!libraries || (libraries.length === 0 && !search)) {
      setItems(libraries ? [] : null);
      return;
    }
    let live = true;
    setItems(null);
    setMore(false);
    setTotal(null);
    const q = remoteQuery(library, parent, search);
    backend
      .remoteItems(id, q)
      .then((r) => {
        if (!live) return;
        setItems(r.items);
        setTotal(r.total ?? null);
        setMore(r.total != null ? r.items.length < r.total : r.items.length >= (q.limit ?? 0));
      })
      .catch((e: Error) => {
        if (!live) return;
        setItems([]);
        setError(e.message);
      });
    return () => {
      live = false;
    };
    // `parent` is derived from the trail.
  }, [id, libraries, library, params.get("trail"), search]);

  useEffect(() => {
    if (itemId == null) {
      setDetail(null);
      return;
    }
    let live = true;
    backend
      .remoteItem(id, itemId)
      .then((d) => live && setDetail(d))
      .catch((e: Error) => live && toast.error(e.message));
    return () => {
      live = false;
    };
  }, [id, itemId]);

  const go = (next: { library?: number | null; trail?: [string, string][]; item?: number | null; q?: string }) => {
    const p: Record<string, string> = {};
    const lib = next.library !== undefined ? next.library : library?.id;
    if (lib != null) p.library = String(lib);
    const nextTrail = next.trail ?? trail;
    if (nextTrail.length) p.trail = JSON.stringify(nextTrail);
    const q = next.q ?? search;
    if (q) p.q = q;
    if (next.item != null) p.item = String(next.item);
    setParams(p);
  };

  const loadMore = () => {
    if (!items || loadingMore) return;
    const q = remoteQuery(library, parent, search);
    const shown = items;
    setLoadingMore(true);
    backend
      .remoteItems(id, { ...q, offset: shown.length })
      .then((r) => {
        const known = new Set(shown.map((i) => i.id));
        const next = [...shown, ...r.items.filter((i) => !known.has(i.id))];
        setItems(next);
        setMore(total != null ? next.length < total && r.items.length > 0 : r.items.length >= (q.limit ?? 0));
      })
      .catch((e: Error) => toast.error(e.message))
      .finally(() => setLoadingMore(false));
  };

  const playable = (items ?? []).filter((i) => isPlayable(i.kind));
  const play = async (item: ItemSummary, single = false) => {
    const list = !single && playable.some((i) => i.id === item.id) ? playable : [item];
    const start = Math.max(0, list.findIndex((i) => i.id === item.id));
    try {
      await backend.playRemote(id, list.map((i) => i.id), start, list.map((i) => i.title));
      navigate("/player");
    } catch (e) {
      const message = (e as Error).message;
      if (needsSignIn(message)) setError(message);
      toast.error(message);
    }
  };

  const download = async (item: ItemSummary, height: number | null) => {
    try {
      await backend.downloadItem(id, item.id, height);
      toast.success(t("Downloading {title}; see Downloads", { title: item.title }));
    } catch (e) {
      toast.error((e as Error).message);
    }
  };

  const linkFor = (i: ItemSummary): string => {
    const p = new URLSearchParams();
    if (library) p.set("library", String(library.id));
    if (isPlayable(i.kind)) {
      if (trail.length) p.set("trail", JSON.stringify(trail));
      if (search) p.set("q", search);
      p.set("item", String(i.id));
    } else {
      const title = i.kind === "season" && i.parentTitle ? `${i.parentTitle} · ${i.title}` : i.title;
      p.set("trail", JSON.stringify([...trail, [`${i.id}:${i.kind}`, title]]));
    }
    return `/remote/${id}?${p}`;
  };

  const title = server?.name ?? t("Kinora server");

  const setQuality = async (value: string) => {
    const height = STREAM_QUALITIES.find((q) => q.value === value)?.height ?? null;
    try {
      setServer(await backend.setRemoteStreamQuality(id, height));
    } catch (e) {
      toast.error((e as Error).message);
    }
  };

  return (
    <>
      <PageHeader
        title={title}
        subtitle={server ? `${server.url} · ${t("signed in as {user}", { user: server.username })}` : undefined}
        actions={
          <>
            {server && (
              <Select
                label={t("Streaming quality")}
                value={streamQualityOf(server)}
                onChange={(v) => void setQuality(v)}
                options={STREAM_QUALITIES.map((q) => ({ value: q.value, label: t(q.label) }))}
              />
            )}
            {playable.length > 1 && (
              <Button variant="primary" icon={Play} onClick={() => void play(playable[0]!)}>
                {t("Play all ({n})", { n: playable.length })}
              </Button>
            )}
          </>
        }
      />

      {needsSignIn(error) ? (
        <EmptyState
          icon={KeyRound}
          title={t("Sign in again")}
          action={
            <Button variant="primary" onClick={() => setSigningIn(true)} disabled={!server}>
              {t("Sign in")}
            </Button>
          }
        >
          {error}
        </EmptyState>
      ) : error ? (
        <EmptyState icon={Server} title={t("The server cannot be reached")} action={<Button icon={RotateCcw} onClick={() => setAttempt((n) => n + 1)}>{t("Try again")}</Button>}>
          {error}
        </EmptyState>
      ) : (
        <>
          <NowPlayingSection id={id} />
          {libraries?.length && !libraryId && !trail.length && !search && !itemId ? (
            <div key={id}>
              <ServerRow id={id} next={false} play={(item) => void play(item, true)} />
              <ServerRow id={id} next play={(item) => void play(item, true)} />
            </div>
          ) : null}
          <div className="mb-4 flex flex-wrap items-center gap-2">
            {(libraries ?? []).map((l) => (
              <Chip key={l.id} active={library?.id === l.id && !search} icon={LibraryBig} onClick={() => go({ library: l.id, trail: [], q: "" })}>
                {l.name}
              </Chip>
            ))}
            <form
              className="relative ml-auto"
              onSubmit={(e) => {
                e.preventDefault();
                go({ trail: [], q: searchText.trim() });
              }}
            >
              <Search size={14} className="absolute top-1/2 left-3 -translate-y-1/2 text-faint" aria-hidden />
              <TextInput aria-label={t("Search this server")} value={searchText} onChange={(e) => setSearchText(e.target.value)} placeholder={t("Search this server")} className="w-56 pl-8" />
            </form>
          </div>

          {(trail.length > 0 || search) && (
            <nav aria-label={t("Path")} className="mb-4 flex flex-wrap items-center gap-1 text-sm">
              <button type="button" onClick={() => go({ trail: [], q: "" })} className="text-muted hover:text-fg">
                {library?.name ?? title}
              </button>
              {search && (
                <span className="flex items-center gap-1">
                  <ChevronRight size={14} className="text-faint" aria-hidden />
                  <span className="font-medium">“{search}”</span>
                </span>
              )}
              {trail.map(([tid, label], i) => (
                <span key={`${i}-${tid}`} className="flex items-center gap-1">
                  <ChevronRight size={14} className="text-faint" aria-hidden />
                  <button type="button" onClick={() => go({ trail: trail.slice(0, i + 1) })} className={i === trail.length - 1 ? "font-medium" : "text-muted hover:text-fg"}>
                    {label}
                  </button>
                </span>
              ))}
            </nav>
          )}

          {parent?.kind === "show" && parentEntry && library && <div className="mb-4">
            <FollowShow info={libraryShow({ id: parent.id, libraryId: library.id, title: parentEntry[1], year: null, poster: null }, id)} />
          </div>}
          {detail && (
            <div className="mb-8 flex gap-5 rounded-2xl border border-line bg-surface p-5" aria-label={t("Selected item")}>
              <Artwork item={detail} className="w-32 shrink-0" />
              <div className="min-w-0 flex-1">
                <h2 className="font-display text-xl font-semibold">{detail.title}</h2>
                <p className="mt-1 text-sm text-muted">{[subtitleOf(detail), formatRuntime(detail.runtimeMs, detail.kind)].filter(Boolean).join(" · ")}</p>
                {(!hideSpoilers || detail.kind !== "episode" || detail.watched) && detail.overview &&
                  <p className="mt-3 line-clamp-4 text-sm leading-relaxed">{detail.overview}</p>}
                <div className="mt-4 flex gap-2">
                  <Button variant="primary" icon={Play} onClick={() => void play(detail)}>
                    {detail.positionMs ? t("Resume") : t("Play")}
                  </Button>
                  {isPlayable(detail.kind) && (
                    <Popover
                      side="bottom"
                      align="left"
                      trigger={(_, toggle) => (
                        <Button icon={Download} onClick={toggle}>
                          {t("Download")}
                        </Button>
                      )}
                    >
                      {(close) => (
                        <>
                          <MenuLabel>{t("Keep a copy on this computer")}</MenuLabel>
                          {DOWNLOAD_QUALITIES.filter((q) => q.height == null || detail.kind !== "track").map((q) => (
                            <MenuItem
                              key={q.label}
                              hint={t(q.hint)}
                              onClick={() => {
                                close();
                                void download(detail, q.height);
                              }}
                            >
                              {t(q.label)}
                            </MenuItem>
                          ))}
                        </>
                      )}
                    </Popover>
                  )}
                  <Button onClick={() => go({ item: null })}>{t("Close")}</Button>
                </div>
              </div>
            </div>
          )}

          {items === null || libraries === null ? (
            <p className="text-sm text-muted">{t("Loading…")}</p>
          ) : libraries.length === 0 && !search ? (
            <EmptyState icon={LibraryBig} title={t("This server has no libraries yet")}>
              {around(t("Add one on the computer that runs the server, in Kinora or with {command}."), "command", <code>kinora-server add-library</code>)}
            </EmptyState>
          ) : items.length === 0 ? (
            <EmptyState icon={LibraryBig} title={search ? t("Nothing found") : t("Nothing here yet")}>
              {search ? t("No title on this server matches. Try another word.") : t("Add files to this library on the server and scan it there.")}
            </EmptyState>
          ) : (
            <>
              <VirtualMediaGrid items={items} linkFor={linkFor} onPlay={(i) => (isPlayable(i.kind) ? void play(i) : navigate(linkFor(i)))} />
              {more && (
                <div className="mt-8 flex flex-col items-center gap-3 text-sm text-muted">
                  {total != null && <span>{t("Showing {n} of {total}", { n: items.length, total })}</span>}
                  <Button onClick={loadMore} disabled={loadingMore}>{t("Load more")}</Button>
                </div>
              )}
            </>
          )}
        </>
      )}

      <SignInDialog
        server={signingIn ? server : null}
        onClose={() => setSigningIn(false)}
        onDone={() => {
          setSigningIn(false);
          setAttempt((n) => n + 1);
        }}
      />
    </>
  );
}
