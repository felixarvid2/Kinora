import { useCallback, useEffect, useState } from "react";
import { Link, NavLink, useParams } from "react-router";
import clsx from "clsx";
import { FolderPlus, HardDrive, Plus, RefreshCw, Server, Square, Trash2, X } from "lucide-react";
import { Button, Card, EmptyState, Field, PageHeader, Select, TextInput, Toggle } from "@/components/ui";
import { useSettings } from "@/stores/settings";
import { useLibraries } from "@/stores/libraries";
import { backend, pickBackupFile, pickFolder, pickHistoryDestination } from "@/services/backend";
import { toast } from "@/stores/toasts";
import { SHORTCUTS, keyLabel } from "@/lib/shortcuts";
import type { AppInfo, AppSettings, LibraryKind, RestoreStatus, ScanReport } from "@/types/api";
import { summarise, useScans, type ScanProgress } from "@/stores/scans";
import { summariseMatch, useMetadata } from "@/stores/metadata";
import { relativeTime } from "@/lib/format";

const TABS = [
  { id: "interface", label: "Interface" },
  { id: "playback", label: "Playback" },
  { id: "subtitles", label: "Subtitles" },
  { id: "libraries", label: "Libraries" },
  { id: "metadata", label: "Metadata" },
  { id: "shortcuts", label: "Shortcuts" },
  { id: "data", label: "Data & backup" },
  { id: "about", label: "About" },
] as const;

export const LIBRARY_KINDS: { value: LibraryKind; label: string }[] = [
  { value: "movies", label: "Movies" },
  { value: "tv", label: "TV shows" },
  { value: "anime", label: "Anime" },
  { value: "music", label: "Music" },
  { value: "home_videos", label: "Home videos" },
  { value: "other", label: "Other videos" },
];

/** Comma separated language codes ⇄ array. */
const toList = (s: string) => s.split(",").map((x) => x.trim()).filter(Boolean);

export function SettingsPage() {
  const { tab = "interface" } = useParams();
  const settings = useSettings((s) => s.settings);
  return (
    <>
      <PageHeader title="Settings" />
      <div className="flex gap-10">
        <nav aria-label="Settings sections" className="flex w-48 shrink-0 flex-col gap-0.5">
          {TABS.map((t) => (
            <NavLink
              key={t.id}
              to={`/settings/${t.id}`}
              className={() =>
                clsx(
                  "rounded-lg px-3 py-2 text-sm font-medium transition-colors",
                  tab === t.id ? "bg-surface-2 text-fg" : "text-muted hover:bg-surface-2/60 hover:text-fg",
                )
              }
            >
              {t.label}
            </NavLink>
          ))}
        </nav>
        <div className="max-w-3xl min-w-0 flex-1 animate-fade-up" key={tab}>
          {!settings ? (
            <p className="text-sm text-muted">Loading…</p>
          ) : tab === "interface" ? (
            <InterfaceTab s={settings} />
          ) : tab === "playback" ? (
            <PlaybackTab s={settings} />
          ) : tab === "subtitles" ? (
            <SubtitlesTab s={settings} />
          ) : tab === "libraries" ? (
            <LibrariesTab />
          ) : tab === "metadata" ? (
            <MetadataTab s={settings} />
          ) : tab === "shortcuts" ? (
            <ShortcutsTab />
          ) : tab === "data" ? (
            <DataTab />
          ) : (
            <AboutTab />
          )}
        </div>
      </div>
    </>
  );
}

function Group({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <Card className="mb-6 divide-y divide-line py-2">
      <h2 className="pt-2 pb-3 text-sm font-semibold">{title}</h2>
      {children}
    </Card>
  );
}

/** Text input that saves on blur or Enter. */
function LazyInput({ value, onCommit, label, ...rest }: { value: string; onCommit: (v: string) => void; label: string } & Omit<React.InputHTMLAttributes<HTMLInputElement>, "value" | "onChange">) {
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  return (
    <TextInput
      aria-label={label}
      value={draft}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={() => draft !== value && onCommit(draft)}
      onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
      {...rest}
    />
  );
}

function InterfaceTab({ s }: { s: AppSettings }) {
  const update = useSettings((x) => x.update);
  return (
    <Group title="Appearance">
      <Field label="Theme">
        <Select
          label="Theme"
          value={s.interface.theme}
          onChange={(v) => update((d) => void (d.interface.theme = v))}
          options={[
            { value: "dark", label: "Dark" },
            { value: "light", label: "Light" },
            { value: "system", label: "Follow system" },
          ]}
        />
      </Field>
      <Field label="Poster size" description="Size of artwork in library grids.">
        <Select
          label="Poster size"
          value={s.interface.poster_size}
          onChange={(v) => update((d) => void (d.interface.poster_size = v))}
          options={[
            { value: "small", label: "Small" },
            { value: "medium", label: "Medium" },
            { value: "large", label: "Large" },
          ]}
        />
      </Field>
      <Toggle
        label="Reduce motion"
        description="Turn off transitions and animations."
        checked={s.interface.reduce_motion}
        onChange={(v) => update((d) => void (d.interface.reduce_motion = v))}
      />
    </Group>
  );
}

function PlaybackTab({ s }: { s: AppSettings }) {
  const update = useSettings((x) => x.update);
  const p = s.playback;
  return (
    <>
      <Group title="Video">
        <Field label="Hardware decoding" description="Uses D3D11VA on Windows, VA-API/NVDEC on Linux and VideoToolbox on macOS, falling back to software when a file or driver is not supported.">
          <Select
            label="Hardware decoding"
            value={p.hardware_decoding}
            onChange={(v) => update((d) => void (d.playback.hardware_decoding = v))}
            options={[
              { value: "auto-safe", label: "Automatic (recommended)" },
              { value: "auto", label: "Automatic, all decoders" },
              { value: "no", label: "Off (software)" },
            ]}
          />
        </Field>
        <Field label="Video display" description="Embedded playback inside the main window is experimental and currently Windows-only; other platforms use the player window.">
          <Select
            label="Video display"
            value={p.video_surface}
            onChange={(v) => update((d) => void (d.playback.video_surface = v))}
            options={[
              { value: "window", label: "Player window" },
              { value: "embedded", label: "Embedded (experimental)" },
            ]}
          />
        </Field>
      </Group>
      <Group title="Defaults">
        <Field label="Volume" description="Starting volume for new players (0–150).">
          <LazyInput label="Default volume" type="number" min={0} max={150} className="w-24" value={String(p.default_volume)} onCommit={(v) => update((d) => void (d.playback.default_volume = Math.round(Number(v))))} />
        </Field>
        <Field label="Seek step" description="Seconds skipped by the arrow keys.">
          <LazyInput label="Seek step" type="number" min={1} max={600} className="w-24" value={String(p.seek_step_seconds)} onCommit={(v) => update((d) => void (d.playback.seek_step_seconds = Number(v)))} />
        </Field>
        <Field label="Preferred audio languages" description="ISO codes in order of preference, e.g. sv, en.">
          <LazyInput label="Preferred audio languages" className="w-56" value={p.audio_languages.join(", ")} onCommit={(v) => update((d) => void (d.playback.audio_languages = toList(v)))} />
        </Field>
      </Group>
      <Group title="Resume and watched state">
        <Field label="Resume after" description="Offer to resume once at least this share of a file was played (%).">
          <LazyInput label="Resume threshold" type="number" min={0} max={50} className="w-24" value={String(p.resume_threshold_percent)} onCommit={(v) => update((d) => void (d.playback.resume_threshold_percent = Number(v)))} />
        </Field>
        <Field label="Mark watched at" description="Count a file as watched past this share (%).">
          <LazyInput label="Watched threshold" type="number" min={50} max={100} className="w-24" value={String(p.watched_threshold_percent)} onCommit={(v) => update((d) => void (d.playback.watched_threshold_percent = Number(v)))} />
        </Field>
      </Group>
    </>
  );
}

function SubtitlesTab({ s }: { s: AppSettings }) {
  const update = useSettings((x) => x.update);
  const sub = s.subtitles;
  return (
    <>
      <Group title="Selection">
        <Field label="Preferred languages" description="ISO codes in order of preference, e.g. sv, en.">
          <LazyInput label="Preferred subtitle languages" className="w-56" value={sub.languages.join(", ")} onCommit={(v) => update((d) => void (d.subtitles.languages = toList(v)))} />
        </Field>
        <Toggle label="Select subtitles automatically" description="Pick a track in a preferred language when a file starts. External .srt/.ass files next to a video are always found." checked={sub.auto_select} onChange={(v) => update((d) => void (d.subtitles.auto_select = v))} />
      </Group>
      <Group title="Style">
        <Field label="Size" description="Scale relative to the default size.">
          <LazyInput label="Subtitle scale" type="number" step={0.1} min={0.3} max={3} className="w-24" value={String(sub.font_scale)} onCommit={(v) => update((d) => void (d.subtitles.font_scale = Number(v)))} />
        </Field>
        <Field label="Font">
          <LazyInput label="Subtitle font" className="w-56" value={sub.font} onCommit={(v) => update((d) => void (d.subtitles.font = v || "sans-serif"))} />
        </Field>
        <Field label="Colours" description="Text and outline.">
          <div className="flex gap-2">
            <input type="color" aria-label="Subtitle colour" value={sub.color} onChange={(e) => update((d) => void (d.subtitles.color = e.target.value.toUpperCase()))} className="h-9 w-12 cursor-pointer rounded-lg border border-line bg-surface-2" />
            <input type="color" aria-label="Subtitle outline colour" value={sub.border_color} onChange={(e) => update((d) => void (d.subtitles.border_color = e.target.value.toUpperCase()))} className="h-9 w-12 cursor-pointer rounded-lg border border-line bg-surface-2" />
          </div>
        </Field>
      </Group>
      <p className="text-xs text-muted">Style changes apply to the next file you open.</p>
    </>
  );
}

const RESCAN_OPTIONS = [
  { value: "0", label: "Never" },
  { value: "15", label: "Every 15 minutes" },
  { value: "60", label: "Every hour" },
  { value: "360", label: "Every 6 hours" },
  { value: "1440", label: "Once a day" },
];

function ScanOptionsGroup() {
  const lib = useSettings((x) => x.settings?.library);
  const update = useSettings((x) => x.update);
  if (!lib) return null;
  const rescan = String(lib.network_rescan_minutes);
  const options = RESCAN_OPTIONS.some((o) => o.value === rescan) ? RESCAN_OPTIONS : [...RESCAN_OPTIONS, { value: rescan, label: `Every ${rescan} minutes` }];
  return (
    <Group title="Scanning">
      <Toggle label="Watch folders" description="Update libraries when files change on local disks." checked={lib.watch_folders} onChange={(v) => update((d) => void (d.library.watch_folders = v))} />
      <Toggle label="Scan at start-up" description="Look for new and changed files in every library when Kinora starts." checked={lib.scan_on_startup} onChange={(v) => update((d) => void (d.library.scan_on_startup = v))} />
      <Toggle label="Generate thumbnails" description="Take a still frame from videos that have no artwork." checked={lib.generate_thumbnails} onChange={(v) => update((d) => void (d.library.generate_thumbnails = v))} />
      <Field label="Rescan network folders" description="Network shares do not report changes, so libraries with folders on them are rescanned on a schedule. While a share is offline its items stay, marked missing.">
        <Select label="Rescan network folders" value={rescan} onChange={(v) => update((d) => void (d.library.network_rescan_minutes = Number(v)))} options={options} />
      </Field>
    </Group>
  );
}

function LibrariesTab() {
  const { libraries, create, remove, addFolder, removeFolder } = useLibraries();
  const { running, lastReport, scan, cancel } = useScans();
  const online = useSettings((x) => x.settings?.metadata.online_lookup ?? false);
  const [name, setName] = useState("");
  const [kind, setKind] = useState<LibraryKind>("movies");
  const add = async () => {
    const lib = await create(name || LIBRARY_KINDS.find((k) => k.value === kind)!.label, kind);
    if (lib) {
      setName("");
      const folder = await pickFolder();
      if (folder) await addFolder(lib.id, folder);
    }
  };
  return (
    <>
      <ScanOptionsGroup />
      <Card className="mb-6">
        <h2 className="mb-3 text-sm font-semibold">Add a library</h2>
        <div className="flex gap-3">
          <TextInput aria-label="Library name" placeholder="Name (optional)" value={name} onChange={(e) => setName(e.target.value)} className="flex-1" />
          <Select label="Library type" value={kind} onChange={setKind} options={LIBRARY_KINDS} />
          <Button variant="primary" icon={Plus} onClick={() => void add()}>Add</Button>
        </div>
        <p className="mt-2 text-xs text-muted">
          The type decides how files are identified and where metadata comes from. Folders on network shares are added from the{" "}
          <Link to="/network" className="underline decoration-dotted hover:text-fg">Network</Link> page.
        </p>
      </Card>
      {libraries.length === 0 ? (
        <EmptyState icon={HardDrive} title="No libraries yet">Add a library and choose the folders it should contain.</EmptyState>
      ) : (
        libraries.map((lib) => (
          <Card key={lib.id} className="mb-4">
            <div className="mb-3 flex items-center gap-3">
              <div className="flex-1">
                <div className="font-semibold">{lib.name}</div>
                <div className="text-xs text-muted">{LIBRARY_KINDS.find((k) => k.value === lib.kind)?.label}</div>
              </div>
              {running[lib.id] ? (
                <Button icon={Square} onClick={() => void cancel(lib.id)}>Stop scan</Button>
              ) : (
                <Button icon={RefreshCw} disabled={!lib.folders.length} onClick={() => void scan(lib.id)}>Scan now</Button>
              )}
              <Button icon={FolderPlus} onClick={async () => { const f = await pickFolder(); if (f) await addFolder(lib.id, f); }}>Add folder</Button>
              <Button
                variant="danger"
                icon={Trash2}
                onClick={() => {
                  if (window.confirm(`Remove the library "${lib.name}"? Your files are not touched.`)) void remove(lib.id);
                }}
              >
                Remove
              </Button>
            </div>
            <ScanStatus progress={running[lib.id]} report={lastReport[lib.id]} lastScanned={lib.folders.map((f) => f.lastScannedAt ?? 0).reduce((a, b) => Math.max(a, b), 0)} />
            {!running[lib.id] && <MatchStatus libraryId={lib.id} online={online} />}
            {lib.folders.length === 0 ? (
              <p className="text-sm text-muted">No folders yet.</p>
            ) : (
              <ul className="flex flex-col gap-1">
                {lib.folders.map((f) => (
                  <li key={f.id} className="flex items-center gap-3 rounded-lg bg-surface-2 px-3 py-2 text-sm">
                    {/^[a-z][a-z0-9+.-]+:\/\//i.test(f.path) ? <Server size={14} className="shrink-0 text-accent" aria-label="Network folder" /> : <HardDrive size={14} className="shrink-0 text-faint" aria-hidden />}
                    <span className="flex-1 truncate font-mono text-xs">{f.path}</span>
                    <button type="button" aria-label={`Remove ${f.path}`} className="text-muted hover:text-danger" onClick={() => void removeFolder(f.id)}>
                      <X size={16} />
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </Card>
        ))
      )}
    </>
  );
}

function MatchStatus({ libraryId, online }: { libraryId: number; online: boolean }) {
  const progress = useMetadata((x) => x.running[libraryId]);
  const report = useMetadata((x) => x.lastReport[libraryId]);
  const { match, cancel } = useMetadata.getState();
  if (!online) return <p className="mb-3 text-xs text-muted">Online metadata is off; titles come from file names.</p>;
  if (progress) {
    const pct = progress.total ? (progress.done / progress.total) * 100 : 0;
    return (
      <div className="mb-3" role="status" aria-label="Metadata lookup">
        <div className="mb-1.5 flex items-center justify-between gap-3 text-xs text-muted">
          <span className="truncate">{progress.total ? `Looking up ${progress.current}` : "Preparing metadata lookup…"}</span>
          {progress.total > 0 && <span className="shrink-0 tabular-nums">{progress.done} / {progress.total}</span>}
          <button className="shrink-0 underline decoration-dotted hover:text-ink" onClick={() => void cancel(libraryId)}>Stop</button>
        </div>
        <div className="h-1 overflow-hidden rounded-full bg-surface-3">
          <div className="accent-gradient h-full transition-[width]" style={{ width: `${pct}%` }} />
        </div>
      </div>
    );
  }
  return (
    <div className="mb-3 flex items-center gap-3 text-xs text-muted" role="status" aria-label="Metadata lookup">
      <span>{report ? `Metadata: ${summariseMatch(report)}${report.stopped ? ` · stopped: ${report.stopped}` : ""}` : "Metadata is looked up after each scan."}</span>
      <button className="underline decoration-dotted hover:text-ink" onClick={() => void match(libraryId, true)}>Match unmatched items</button>
    </div>
  );
}

function ScanStatus({ progress, report, lastScanned }: { progress?: ScanProgress; report?: ScanReport; lastScanned: number }) {
  if (progress) {
    const pct = progress.total ? (progress.done / progress.total) * 100 : 0;
    return (
      <div className="mb-3" role="status">
        <div className="mb-1.5 flex justify-between text-xs text-muted">
          <span className="truncate">{progress.total ? `Reading ${progress.current.split(/[\\/]/).pop()}` : "Looking for files…"}</span>
          {progress.total > 0 && <span className="shrink-0 tabular-nums">{progress.done} / {progress.total}</span>}
        </div>
        <div className="h-1 overflow-hidden rounded-full bg-surface-3">
          <div className={progress.total ? "accent-gradient h-full transition-[width]" : "accent-gradient h-full w-1/3 animate-pulse"} style={progress.total ? { width: `${pct}%` } : undefined} />
        </div>
      </div>
    );
  }
  if (report) {
    return (
      <p className="mb-3 text-xs text-muted" role="status">
        Last scan: {summarise(report)} · {(report.durationMs / 1000).toFixed(1)} s
        {report.errors.length > 0 && <span title={report.errors.map(([p, e]) => `${p}: ${e}`).join("\n")} className="ml-1 text-danger underline decoration-dotted">details</span>}
      </p>
    );
  }
  if (lastScanned) return <p className="mb-3 text-xs text-muted">Last scanned {relativeTime(lastScanned)}</p>;
  return null;
}

function MetadataTab({ s }: { s: AppSettings }) {
  const update = useSettings((x) => x.update);
  const m = s.metadata;
  return (
    <Group title="Online metadata">
      <Toggle label="Look up metadata online" description="Off keeps Kinora completely offline; files are still organised from their names." checked={m.online_lookup} onChange={(v) => update((d) => void (d.metadata.online_lookup = v))} />
      <Field label="Language" description="BCP 47 tag, e.g. sv-SE or en-US.">
        <LazyInput label="Metadata language" className="w-32" value={m.language} onCommit={(v) => update((d) => void (d.metadata.language = v || "en-US"))} />
      </Field>
      <Field label="TMDB API key" description="Needed for movie and TV posters from The Movie Database. Free for personal use at themoviedb.org. Without it, TV metadata comes from TVmaze.">
        <LazyInput label="TMDB API key" type="password" className="w-64" placeholder="Not set" value={m.tmdb_api_key ?? ""} onCommit={(v) => update((d) => void (d.metadata.tmdb_api_key = v.trim() || null))} />
      </Field>
    </Group>
  );
}

function ShortcutsTab() {
  return (
    <Card>
      <table className="w-full text-sm">
        <tbody>
          {SHORTCUTS.map((s) => (
            <tr key={s.label} className="border-b border-line last:border-0">
              <td className="py-2.5">{s.label}</td>
              <td className="py-2.5 text-right">
                {s.keys.map((k) => (
                  <kbd key={k} className="ml-1.5 rounded-md border border-line bg-surface-2 px-2 py-0.5 font-mono text-xs">{keyLabel(k)}</kbd>
                ))}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      <p className="mt-3 text-xs text-muted">When video plays in the player window, mpv's own keys (space, arrows, f, …) work there too.</p>
    </Card>
  );
}

function DataTab() {
  const [info, setInfo] = useState<AppInfo | null>(null);
  useEffect(() => void backend.appInfo().then(setInfo).catch(() => undefined), []);
  return (
    <Group title="Your data">
      <Field label="Data folder" description="Database, artwork cache, logs, screenshots and backups. All of it belongs to you.">
        <span className="font-mono text-xs text-muted">{info?.dataDir ?? "…"}</span>
      </Field>
      <Field label="Back up library" description="Writes a consistent copy of the library database (watch history, resume points, libraries, settings).">
        <Button
          onClick={async () => {
            try {
              toast.success(`Backup written to ${await backend.backupDatabase()}`);
            } catch (e) {
              toast.error((e as Error).message);
            }
          }}
        >
          Back up now
        </Button>
      </Field>
      <RestoreField />
      <Field label="Export watch history" description="Everything you have played, with dates and positions, as CSV (for spreadsheets) or JSON.">
        <Button
          onClick={async () => {
            const dest = await pickHistoryDestination();
            if (!dest) return;
            try {
              const n = await backend.exportHistory(dest);
              toast.success(`${n} ${n === 1 ? "entry" : "entries"} exported to ${dest}`);
            } catch (e) {
              toast.error((e as Error).message);
            }
          }}
        >
          Export…
        </Button>
      </Field>
    </Group>
  );
}

function RestoreField() {
  const [status, setStatus] = useState<RestoreStatus | null>(null);
  const refresh = useCallback(() => void backend.restoreStatus().then(setStatus).catch(() => undefined), []);
  useEffect(refresh, [refresh]);
  const choose = async () => {
    const path = await pickBackupFile();
    if (!path) return;
    if (!window.confirm("Replace your library with this backup when Kinora restarts? Your current library is kept in the backups folder.")) return;
    try {
      await backend.restoreDatabase(path);
      toast.success("The backup is checked and will be restored when Kinora restarts");
    } catch (e) {
      toast.error((e as Error).message);
    }
    refresh();
  };
  return (
    <Field
      label="Restore from a backup"
      description={
        status?.pending
          ? "A checked backup replaces your library when Kinora restarts."
          : status?.previousKeptAt
            ? `A backup was restored at this start. Your previous library is kept at ${status.previousKeptAt}.`
            : "Checks the backup first, then replaces your library at the next start. Your current library is kept in the backups folder."
      }
    >
      {status?.pending ? (
        <div className="flex gap-2">
          <Button
            onClick={async () => {
              await backend.cancelRestore().catch((e: Error) => toast.error(e.message));
              refresh();
            }}
          >
            Cancel restore
          </Button>
          <Button variant="primary" onClick={() => void backend.restartApp()}>
            Restart now
          </Button>
        </div>
      ) : (
        <Button onClick={() => void choose()}>Restore…</Button>
      )}
    </Field>
  );
}

function AboutTab() {
  const [info, setInfo] = useState<AppInfo | null>(null);
  useEffect(() => void backend.appInfo().then(setInfo).catch(() => undefined), []);
  return (
    <Card>
      <div className="mb-5 flex items-center gap-4">
        <img src="/kinora.svg" alt="" className="size-14" />
        <div>
          <div className="font-display text-2xl font-semibold">Kinora</div>
          <div className="text-sm text-muted">
            Version {info?.version ?? "…"} · {info?.os}/{info?.arch} · schema {info?.schemaVersion ?? "…"}
          </div>
        </div>
      </div>
      <p className="text-sm leading-relaxed text-muted">
        A local-first media center. Playback by libmpv, media analysis by FFmpeg. Licensed under the GNU GPL v3 or later.
      </p>
      <p className="mt-3 flex items-center gap-3 text-xs leading-relaxed text-faint">
        <a href="https://www.themoviedb.org" target="_blank" rel="noreferrer" className="shrink-0">
          <img src="/tmdb-attribution.svg" alt="TMDB" className="h-3" />
        </a>
        <span>This product uses the TMDB API but is not endorsed or certified by TMDB.</span>
      </p>
      <p className="mt-2 text-xs leading-relaxed text-faint">
        TV data from{" "}
        <a className="underline" href="https://www.tvmaze.com" target="_blank" rel="noreferrer">TVmaze</a>, licensed{" "}
        <a className="underline" href="https://creativecommons.org/licenses/by-sa/4.0/" target="_blank" rel="noreferrer">CC BY-SA 4.0</a>. Music data
        from <a className="underline" href="https://musicbrainz.org" target="_blank" rel="noreferrer">MusicBrainz</a> (CC0) and the
        Cover Art Archive. Metadata is cached locally and refreshed at most every two weeks.
      </p>
    </Card>
  );
}
