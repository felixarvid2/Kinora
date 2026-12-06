import { useCallback, useEffect, useState, type FormEvent } from "react";
import { Link, useNavigate, useParams, useSearchParams } from "react-router";
import { ChevronRight, File, Folder, FolderOpen, Globe, KeyRound, LibraryBig, Link2, ListVideo, Music, Play, Plus, Radio, RefreshCw, Server, Trash2 } from "lucide-react";
import { Button, Card, EmptyState, IconButton, PageHeader, Section, Select, TextInput } from "@/components/ui";
import { Dialog } from "@/components/Dialog";
import { backend } from "@/services/backend";
import { usePlayer } from "@/stores/player";
import { toast } from "@/stores/toasts";
import { formatTime, relativeTime } from "@/lib/format";
import { formatBytes } from "@/lib/items";
import { useLibraries } from "@/stores/libraries";
import { LIBRARY_KINDS } from "@/pages/Settings";
import { RemoteServersSection } from "@/pages/RemoteServer";
import type { HistoryEntry, LibraryKind, MediaServer, MediaServerListing, NetworkListing, NetworkSource } from "@/types/api";

const PROTOCOLS = ["http://", "https://", "rtsp://", "rtmp://", "ftp://", "smb://", "udp://"];

export function isStreamUrl(value: string): boolean {
  return /^[a-z][a-z0-9+.-]+:\/\/./i.test(value.trim());
}

/** Whether an address names an SMB share or a WebDAV folder Kinora can save. */
export function isShareAddress(uri: string): boolean {
  const u = uri.trim();
  return /^(smb:\/\/|\\\\)[^/\\@]+[/\\]+[^/\\]+/i.test(u) || /^https?:\/\/[^/@\s]+(\/[^@]*)?$/i.test(u);
}

/** A friendly default name for a share address: its last folder, or the share or server. */
export function nameForAddress(uri: string): string {
  const web = /^https?:\/\/([^/@\s]+)\/*(.*?)\/*$/i.exec(uri.trim());
  if (web) {
    const parts = web[2]!.split("/").filter(Boolean).map((p) => {
      try {
        return decodeURIComponent(p);
      } catch {
        return p;
      }
    });
    return parts.length ? parts[parts.length - 1]! : web[1]!;
  }
  const m = /^(?:smb:\/\/|\\\\)([^/\\]+)[/\\]+(.+?)[/\\]*$/i.exec(uri.trim());
  if (!m) return "";
  const parts = m[2]!.split(/[/\\]+/).filter(Boolean);
  return parts.length > 1 ? parts[parts.length - 1]! : `${parts[0]} on ${m[1]}`;
}

export function NetworkPage() {
  const [url, setUrl] = useState("");
  const [recent, setRecent] = useState<HistoryEntry[]>([]);
  const [sources, setSources] = useState<NetworkSource[] | null>(null);
  const [adding, setAdding] = useState(false);
  const [servers, setServers] = useState<MediaServer[] | null>(null);
  const [searching, setSearching] = useState(false);
  const open = usePlayer((p) => p.open);
  const navigate = useNavigate();

  const findServers = useCallback((refresh: boolean) => {
    setSearching(true);
    void backend
      .mediaServers(refresh)
      .then(setServers)
      .catch((e: Error) => {
        setServers([]);
        toast.error(e.message);
      })
      .finally(() => setSearching(false));
  }, []);

  const loadSources = useCallback(() => {
    void backend
      .networkSources()
      .then(setSources)
      .catch((e: Error) => {
        setSources([]);
        toast.error(e.message);
      });
  }, []);

  useEffect(() => {
    loadSources();
    findServers(false);
    void backend
      .playbackHistory(200)
      .then((h) => {
        const seen = new Set<string>();
        setRecent(
          h.filter((e) => isStreamUrl(e.location) && !e.location.toLowerCase().startsWith("smb://") && !seen.has(e.location) && seen.add(e.location)).slice(0, 10),
        );
      })
      .catch(() => undefined);
  }, [loadSources, findServers]);

  const play = async (location: string) => {
    if (await open(location)) navigate("/player");
  };

  const remove = async (s: NetworkSource) => {
    if (!window.confirm(`Remove the network location “${s.name}”? Its saved password is deleted from the system keychain. Nothing on the server is touched.`)) return;
    try {
      await backend.removeNetworkSource(s.id);
      toast.success(`Removed ${s.name}`);
      loadSources();
    } catch (e) {
      toast.error((e as Error).message);
    }
  };

  return (
    <>
      <PageHeader title="Network" subtitle="Browse shared folders on your network and stream from URLs." />

      <Section
        title="Network locations"
        action={
          <Button icon={Plus} onClick={() => setAdding(true)}>
            Add location
          </Button>
        }
      >
        {sources && sources.length === 0 ? (
          <EmptyState
            icon={Server}
            title="No network locations yet"
            action={
              <Button variant="primary" icon={Plus} onClick={() => setAdding(true)}>
                Add an SMB share
              </Button>
            }
          >
            Add a shared folder from a NAS or another computer (SMB 2/3), or a WebDAV folder (NAS web folders, Nextcloud).
            Kinora connects to it directly, without mounting it, and keeps the password in your system keychain.
          </EmptyState>
        ) : (
          <ul className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3" aria-label="Network locations">
            {(sources ?? []).map((s) => (
              <li key={s.id} className="group flex items-center gap-3 rounded-2xl border border-line bg-surface p-4 hover:border-accent/60">
                <Link to={`/network/${s.id}`} className="flex min-w-0 flex-1 items-center gap-3">
                  <span className="flex size-10 shrink-0 items-center justify-center rounded-xl bg-accent-soft text-accent">
                    <Server size={18} aria-hidden />
                  </span>
                  <span className="min-w-0">
                    <span className="block truncate text-sm font-semibold">{s.name}</span>
                    <span className="block truncate text-xs text-muted">{s.uri}</span>
                    <span className="mt-0.5 flex items-center gap-1 text-xs text-faint">
                      <span className="rounded bg-surface-2 px-1.5 py-px font-medium uppercase tracking-wide">{s.kind === "webdav" ? "WebDAV" : "SMB"}</span>
                      <KeyRound size={11} aria-hidden className="ml-1" /> {s.username ? s.username : "Guest"}
                    </span>
                  </span>
                </Link>
                <IconButton icon={Trash2} label={`Remove ${s.name}`} onClick={() => void remove(s)} />
              </li>
            ))}
          </ul>
        )}
      </Section>

      <RemoteServersSection />

      <Section
        title="Media servers on this network"
        action={
          <Button icon={RefreshCw} onClick={() => findServers(true)} disabled={searching}>
            {searching ? "Searching…" : "Search again"}
          </Button>
        }
      >
        {servers === null ? (
          <p className="text-sm text-muted">Searching the local network…</p>
        ) : servers.length === 0 ? (
          <EmptyState icon={Radio} title="No media servers found">
            DLNA/UPnP media servers (a NAS media server, minidlna, Gerbera, or the DLNA option of Plex or Jellyfin) on your local network
            show up here. If yours is missing, check that it is running and that your firewall allows UPnP discovery (UDP port 1900).
          </EmptyState>
        ) : (
          <ul className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3" aria-label="Media servers">
            {servers.map((s) => (
              <li key={s.location}>
                <Link
                  to={`/network/dlna?${new URLSearchParams({ server: s.location })}`}
                  className="flex items-center gap-3 rounded-2xl border border-line bg-surface p-4 hover:border-accent/60"
                >
                  <span className="flex size-10 shrink-0 items-center justify-center rounded-xl bg-accent-soft text-accent">
                    <Radio size={18} aria-hidden />
                  </span>
                  <span className="min-w-0">
                    <span className="block truncate text-sm font-semibold">{s.name}</span>
                    <span className="block truncate text-xs text-muted">{s.model ?? new URL(s.location).host}</span>
                    <span className="mt-0.5 flex items-center gap-1 text-xs text-faint">
                      <span className="rounded bg-surface-2 px-1.5 py-px font-medium uppercase tracking-wide">DLNA</span>
                      <span className="ml-1">{new URL(s.location).hostname}</span>
                    </span>
                  </span>
                </Link>
              </li>
            ))}
          </ul>
        )}
      </Section>

      <Section title="Open a stream">
        <Card>
          <form
            className="flex gap-3"
            onSubmit={(e) => {
              e.preventDefault();
              if (isStreamUrl(url)) void play(url.trim());
            }}
          >
            <div className="relative flex-1">
              <Link2 size={16} className="absolute top-1/2 left-3 -translate-y-1/2 text-faint" />
              <TextInput
                aria-label="Stream URL"
                value={url}
                onChange={(e) => setUrl(e.target.value)}
                placeholder="https://example.com/stream.m3u8"
                className="h-11 w-full pl-9"
              />
            </div>
            <Button type="submit" variant="primary" icon={Play} className="h-11" disabled={!isStreamUrl(url)}>
              Play
            </Button>
          </form>
          <p className="mt-3 text-xs leading-relaxed text-muted">
            Plays HTTP(S) files, HLS (.m3u8) and MPEG-DASH (.mpd) streams, RTSP/RTMP cameras and FTP through mpv and FFmpeg.
            Supported prefixes: {PROTOCOLS.join(" ")}. An address inside a saved network location (SMB or WebDAV) plays through
            Kinora's own client, with the saved password.
          </p>
        </Card>
      </Section>

      {recent.length > 0 && (
        <Section title="Recent streams">
          <ul className="divide-y divide-line overflow-hidden rounded-2xl border border-line bg-surface">
            {recent.map((r) => (
              <li key={r.id}>
                <button type="button" onClick={() => void play(r.location)} className="flex w-full items-center gap-4 px-5 py-3 text-left hover:bg-surface-2">
                  <Globe size={16} className="shrink-0 text-faint" />
                  <span className="min-w-0 flex-1 truncate text-sm">{r.title || r.location}</span>
                  <span className="shrink-0 text-xs text-muted">{relativeTime(r.startedAt)}</span>
                </button>
              </li>
            ))}
          </ul>
        </Section>
      )}

      <AddLocationDialog
        open={adding}
        onClose={() => setAdding(false)}
        onAdded={(s) => {
          setAdding(false);
          loadSources();
          navigate(`/network/${s.id}`);
        }}
      />
    </>
  );
}

function Labelled({ label, hint, children }: { label: string; hint?: string; children: React.ReactNode }) {
  return (
    <label className="block">
      <span className="text-sm font-medium">{label}</span>
      {hint && <span className="ml-2 text-xs text-faint">{hint}</span>}
      <div className="mt-1.5">{children}</div>
    </label>
  );
}

function AddLocationDialog({ open, onClose, onAdded }: { open: boolean; onClose: () => void; onAdded: (s: NetworkSource) => void }) {
  const [uri, setUri] = useState("");
  const [name, setName] = useState("");
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState<"test" | "save" | null>(null);
  const [result, setResult] = useState<{ ok: boolean; text: string } | null>(null);

  useEffect(() => {
    if (open) {
      setUri("");
      setName("");
      setUsername("");
      setPassword("");
      setResult(null);
    }
  }, [open]);

  const valid = isShareAddress(uri);
  const shownName = name.trim() || nameForAddress(uri);

  const test = async () => {
    setBusy("test");
    setResult(null);
    try {
      const n = await backend.testNetworkSource(uri.trim(), username.trim() || null, password || null);
      setResult({ ok: true, text: `Connected. The folder has ${n} ${n === 1 ? "entry" : "entries"}.` });
    } catch (e) {
      setResult({ ok: false, text: (e as Error).message });
    } finally {
      setBusy(null);
    }
  };

  const save = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!valid || !shownName) return;
    setBusy("save");
    setResult(null);
    try {
      const s = await backend.addNetworkSource(shownName, uri.trim(), username.trim() || null, password || null);
      toast.success(`Added ${s.name}`);
      onAdded(s);
    } catch (err) {
      setResult({ ok: false, text: (err as Error).message });
    } finally {
      setBusy(null);
    }
  };

  return (
    <Dialog
      open={open}
      title="Add a network location"
      onClose={onClose}
      footer={
        <>
          <Button onClick={() => void test()} disabled={!valid || busy !== null}>
            {busy === "test" ? "Connecting…" : "Test connection"}
          </Button>
          <Button variant="primary" onClick={() => void save()} disabled={!valid || !shownName || busy !== null}>
            {busy === "save" ? "Saving…" : "Save"}
          </Button>
        </>
      }
    >
      <form className="space-y-4" onSubmit={save}>
        <Labelled label="Address" hint="smb://server/share/folder or https://server/webdav/folder">
          <TextInput aria-label="Address" value={uri} onChange={(e) => setUri(e.target.value)} placeholder="smb://nas.local/media" className="w-full" autoFocus />
        </Labelled>
        <Labelled label="Name">
          <TextInput aria-label="Name" value={name} onChange={(e) => setName(e.target.value)} placeholder={nameForAddress(uri) || "Living room NAS"} className="w-full" />
        </Labelled>
        <div className="grid grid-cols-2 gap-3">
          <Labelled label="User name" hint="empty for guest">
            <TextInput aria-label="User name" value={username} onChange={(e) => setUsername(e.target.value)} autoComplete="off" className="w-full" />
          </Labelled>
          <Labelled label="Password">
            <TextInput aria-label="Password" type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="new-password" className="w-full" />
          </Labelled>
        </div>
        <button type="submit" hidden />
        <p className="text-xs leading-relaxed text-muted">
          The connection is checked before the location is saved. The password goes to your system keychain, never into
          Kinora's database. WebDAV uses HTTP Basic authentication; use https:// so the password is encrypted on the way.
        </p>
        {result && (
          <p role="status" className={result.ok ? "text-sm text-accent" : "text-sm text-red-400"}>
            {result.text}
          </p>
        )}
      </form>
    </Dialog>
  );
}

export function NetworkBrowserPage() {
  const { id } = useParams();
  const [params, setParams] = useSearchParams();
  const path = params.get("path") ?? "";
  const [listing, setListing] = useState<NetworkListing | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const navigate = useNavigate();

  useEffect(() => {
    let live = true;
    setError(null);
    backend
      .browseNetwork(Number(id), path)
      .then((l) => live && setListing(l))
      .catch((e: Error) => live && setError(e.message));
    return () => {
      live = false;
    };
  }, [id, path]);

  const go = (p: string) => setParams(p ? { path: p } : {});
  const playable = listing?.entries.filter((e) => e.playable) ?? [];

  const playFrom = async (location: string) => {
    const i = Math.max(0, playable.findIndex((e) => e.location === location));
    try {
      await backend.playLocations(playable.map((e) => e.location), i);
      navigate("/player");
    } catch (e) {
      toast.error((e as Error).message);
    }
  };

  const crumbs = path ? path.split("/") : [];
  const title = listing?.source.name ?? "Network location";

  return (
    <>
      <PageHeader
        title={title}
        subtitle={listing?.location}
        actions={
          listing && (
            <>
              <Button icon={LibraryBig} onClick={() => setAdding(true)}>
                Add to library
              </Button>
              {playable.length > 0 && (
                <Button variant="primary" icon={ListVideo} onClick={() => void playFrom(playable[0]!.location)}>
                  Play folder ({playable.length})
                </Button>
              )}
            </>
          )
        }
      />
      <nav aria-label="Folder path" className="mb-4 flex flex-wrap items-center gap-1 text-sm">
        <Link to="/network" className="text-muted hover:text-fg">
          Network
        </Link>
        <ChevronRight size={14} className="text-faint" aria-hidden />
        <button type="button" onClick={() => go("")} className={crumbs.length ? "text-muted hover:text-fg" : "font-medium"}>
          {title}
        </button>
        {crumbs.map((c, i) => (
          <span key={i} className="flex items-center gap-1">
            <ChevronRight size={14} className="text-faint" aria-hidden />
            <button type="button" onClick={() => go(crumbs.slice(0, i + 1).join("/"))} className={i === crumbs.length - 1 ? "font-medium" : "text-muted hover:text-fg"}>
              {c}
            </button>
          </span>
        ))}
      </nav>

      {error ? (
        <EmptyState icon={Server} title="This folder cannot be opened" action={<Button onClick={() => go(path)}>Try again</Button>}>
          {error}
        </EmptyState>
      ) : !listing ? (
        <p className="text-sm text-muted">Connecting…</p>
      ) : listing.entries.length === 0 ? (
        <EmptyState icon={FolderOpen} title="This folder is empty" />
      ) : (
        <ul aria-label="Folder contents" className="divide-y divide-line overflow-hidden rounded-2xl border border-line bg-surface">
          {listing.entries.map((e) => {
            const Icon = e.isDir ? Folder : e.playable ? Play : File;
            const inner = (
              <>
                <Icon size={16} className={e.isDir || e.playable ? "shrink-0 text-accent" : "shrink-0 text-faint"} aria-hidden />
                <span className="min-w-0 flex-1 truncate text-sm">{e.name}</span>
                {!e.isDir && <span className="shrink-0 text-xs text-muted">{formatBytes(e.size)}</span>}
                {e.modified && <span className="hidden w-28 shrink-0 text-right text-xs text-faint sm:block">{relativeTime(e.modified)}</span>}
              </>
            );
            return (
              <li key={e.name}>
                {e.isDir || e.playable ? (
                  <button
                    type="button"
                    onClick={() => (e.isDir ? go(path ? `${path}/${e.name}` : e.name) : void playFrom(e.location))}
                    className="flex w-full items-center gap-4 px-5 py-3 text-left hover:bg-surface-2"
                  >
                    {inner}
                  </button>
                ) : (
                  <div className="flex items-center gap-4 px-5 py-3 opacity-60">{inner}</div>
                )}
              </li>
            );
          })}
        </ul>
      )}
      {listing && <AddToLibraryDialog open={adding} location={listing.location} folderName={crumbs[crumbs.length - 1] ?? listing.source.name} onClose={() => setAdding(false)} />}
    </>
  );
}

/** Folders opened on the way down, as [id, title] pairs. */
export function parseTrail(raw: string | null): [string, string][] {
  if (!raw) return [];
  try {
    const v: unknown = JSON.parse(raw);
    return Array.isArray(v) ? v.filter((p): p is [string, string] => Array.isArray(p) && p.length === 2 && p.every((x) => typeof x === "string")) : [];
  } catch {
    return [];
  }
}

export function MediaServerPage() {
  const [params, setParams] = useSearchParams();
  const server = params.get("server") ?? "";
  const trail = parseTrail(params.get("trail"));
  const id = trail.length ? trail[trail.length - 1]![0] : "0";
  const [listing, setListing] = useState<MediaServerListing | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const navigate = useNavigate();

  useEffect(() => {
    let live = true;
    setError(null);
    setListing(null);
    backend
      .browseMediaServer(server, id)
      .then((l) => live && setListing(l))
      .catch((e: Error) => live && setError(e.message));
    return () => {
      live = false;
    };
  }, [server, id, attempt]);

  const go = (t: [string, string][]) => setParams(t.length ? { server, trail: JSON.stringify(t) } : { server });
  const playable = listing?.entries.filter((e) => e.playable && e.url) ?? [];

  const playFrom = async (entryId: string) => {
    const i = Math.max(0, playable.findIndex((e) => e.id === entryId));
    try {
      await backend.playLocations(
        playable.map((e) => e.url!),
        i,
        playable.map((e) => e.title),
      );
      navigate("/player");
    } catch (e) {
      toast.error((e as Error).message);
    }
  };

  const title = listing?.server.name ?? "Media server";

  return (
    <>
      <PageHeader
        title={title}
        subtitle={listing ? `DLNA media server${listing.server.model ? ` · ${listing.server.model}` : ""}` : undefined}
        actions={
          playable.length > 0 && (
            <Button variant="primary" icon={ListVideo} onClick={() => void playFrom(playable[0]!.id)}>
              Play folder ({playable.length})
            </Button>
          )
        }
      />
      <nav aria-label="Folder path" className="mb-4 flex flex-wrap items-center gap-1 text-sm">
        <Link to="/network" className="text-muted hover:text-fg">
          Network
        </Link>
        <ChevronRight size={14} className="text-faint" aria-hidden />
        <button type="button" onClick={() => go([])} className={trail.length ? "text-muted hover:text-fg" : "font-medium"}>
          {title}
        </button>
        {trail.map(([tid, t], i) => (
          <span key={`${i}-${tid}`} className="flex items-center gap-1">
            <ChevronRight size={14} className="text-faint" aria-hidden />
            <button type="button" onClick={() => go(trail.slice(0, i + 1))} className={i === trail.length - 1 ? "font-medium" : "text-muted hover:text-fg"}>
              {t}
            </button>
          </span>
        ))}
      </nav>

      {error ? (
        <EmptyState icon={Radio} title="This folder cannot be opened" action={<Button onClick={() => setAttempt((n) => n + 1)}>Try again</Button>}>
          {error}
        </EmptyState>
      ) : !listing ? (
        <p className="text-sm text-muted">Connecting…</p>
      ) : listing.entries.length === 0 ? (
        <EmptyState icon={FolderOpen} title="This folder is empty" />
      ) : (
        <ul aria-label="Folder contents" className="divide-y divide-line overflow-hidden rounded-2xl border border-line bg-surface">
          {listing.entries.map((e) => {
            const Icon = e.isDir ? Folder : e.playable ? (e.kind === "audio" ? Music : Play) : File;
            const inner = (
              <>
                <Icon size={16} className={e.isDir || e.playable ? "shrink-0 text-accent" : "shrink-0 text-faint"} aria-hidden />
                <span className="min-w-0 flex-1 truncate text-sm">{e.title}</span>
                {e.isDir && e.childCount !== null && <span className="shrink-0 text-xs text-muted">{e.childCount} {e.childCount === 1 ? "item" : "items"}</span>}
                {e.durationMs !== null && <span className="shrink-0 text-xs text-muted">{formatTime(e.durationMs / 1000)}</span>}
                {e.size !== null && <span className="hidden w-20 shrink-0 text-right text-xs text-faint sm:block">{formatBytes(e.size)}</span>}
              </>
            );
            return (
              <li key={e.id}>
                {e.isDir || e.playable ? (
                  <button
                    type="button"
                    onClick={() => (e.isDir ? go([...trail, [e.id, e.title]]) : void playFrom(e.id))}
                    className="flex w-full items-center gap-4 px-5 py-3 text-left hover:bg-surface-2"
                  >
                    {inner}
                  </button>
                ) : (
                  <div className="flex items-center gap-4 px-5 py-3 opacity-60">{inner}</div>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </>
  );
}

const NEW = "new";

function AddToLibraryDialog({ open, location, folderName, onClose }: { open: boolean; location: string; folderName: string; onClose: () => void }) {
  const { libraries, refresh } = useLibraries();
  const [target, setTarget] = useState<string>(NEW);
  const [kind, setKind] = useState<LibraryKind>("movies");
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const navigate = useNavigate();

  useEffect(() => {
    if (!open) return;
    void refresh();
    setName("");
    // A folder named like a library kind suggests it.
    const guess = LIBRARY_KINDS.find((k) => k.label.toLowerCase().startsWith(folderName.toLowerCase().slice(0, 4)));
    setKind(guess?.value ?? "movies");
  }, [open, folderName, refresh]);

  useEffect(() => {
    if (open) setTarget(libraries[0] ? String(libraries[0].id) : NEW);
  }, [open, libraries]);

  const save = async () => {
    setBusy(true);
    try {
      let id = Number(target);
      if (target === NEW) {
        const lib = await backend.createLibrary(name.trim() || folderName, kind);
        id = lib.id;
      }
      await backend.addLibraryFolder(id, location);
      await refresh();
      toast.success(`Added ${location} to the library. Scanning…`);
      onClose();
      navigate("/settings/libraries");
    } catch (e) {
      toast.error((e as Error).message);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      open={open}
      title="Add this folder to a library"
      onClose={onClose}
      footer={
        <Button variant="primary" onClick={() => void save()} disabled={busy}>
          {busy ? "Adding…" : "Add folder"}
        </Button>
      }
    >
      <div className="space-y-4">
        <p className="truncate font-mono text-xs text-muted">{location}</p>
        <Labelled label="Library">
          <Select
            label="Library"
            value={target}
            onChange={setTarget}
            options={[...libraries.map((l) => ({ value: String(l.id), label: l.name })), { value: NEW, label: "New library…" }]}
          />
        </Labelled>
        {target === NEW && (
          <div className="grid grid-cols-2 gap-3">
            <Labelled label="Name">
              <TextInput aria-label="Library name" value={name} onChange={(e) => setName(e.target.value)} placeholder={folderName} className="w-full" />
            </Labelled>
            <Labelled label="Type">
              <Select label="Library type" value={kind} onChange={setKind} options={LIBRARY_KINDS} />
            </Labelled>
          </div>
        )}
        <p className="text-xs leading-relaxed text-muted">
          Network folders are rescanned on a schedule (Settings → Libraries). While the share is offline, its items stay in the
          library, marked missing.
        </p>
      </div>
    </Dialog>
  );
}
