import { changeHomeSection, homeLabels, homeLayout } from "@/services/homeLayout";
import { mobileBudget, setMobileBudget, type MobileBudget } from "@/services/preloadPolicy";
import { CustomPages } from "@/components/CustomPages";
import { StreamConnections } from "@/components/StreamConnections";
import { PairPhone } from "@/components/PairPhone";
import { Profiles } from "@/components/Profiles";
import { WatchAccounts } from "@/components/WatchAccounts";
import { PlayPreferencesPanel } from "@/components/PlayPreferences";
import { Fragment, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { Link, NavLink, useParams } from "react-router";
import clsx from "clsx";
import { ArrowDown, ArrowUp, FolderPlus, HardDrive, Plus, RefreshCw, Server, Square, Trash2, X } from "lucide-react";
import { Button, Card, EmptyState, ErrorState, Field, IconButton, PageHeader, Select, TextInput, Toggle } from "@/components/ui";
import { castHistory, type CastStage, diagnosticSnapshot, setMeasuring, startupTimes } from "@/services/startupTimes";
import { healthRevision, subscribeHealth } from "@/services/playbackHealth";
import { Timeline } from "@/components/PlaybackHealth";
import { Dialog } from "@/components/Dialog";
import type { AppInfo } from "@/types/api";
import { UpdateSettings } from "@/components/AppUpdates";
import { SubtitleLanguages } from "@/components/SubtitleLanguages";
import { AudioMode } from "@/components/AudioMode";
import { subtitleProviders } from "@/services/subtitleProviders";
import { useSettings } from "@/stores/settings";
import { useLibraries } from "@/stores/libraries";
import { backend, pickBackupDestination, pickBackupFile, pickDiagnosticsDestination, pickFolder, pickHistoryDestination } from "@/services/backend";
import { hasAppUpdates, isAndroid, isTv } from "@/lib/device";
import { useLoad } from "@/hooks/useLoad";
import { toast } from "@/stores/toasts";
import { SHORTCUTS, keyLabel, shortcutLabel } from "@/lib/shortcuts";
import type { AppSettings, LibraryKind, ScanReport } from "@/types/api";
import { summarise, useScans, type ScanProgress } from "@/stores/scans";
import { summariseMatch, useMetadata } from "@/stores/metadata";
import { relativeTime } from "@/lib/format";
import { msg, t, tn } from "@/i18n";

/** The tabs, in order. `docs/USER_GUIDE.md` has a section for each (tested). */
export const SETTINGS_TABS = [
  { id: "interface", label: msg("Interface") },
  { id: "playback", label: msg("Playback") },
  { id: "subtitles", label: msg("Subtitles") },
  { id: "streams", label: msg("Streams") },
  { id: "pages", label: msg("Pages you add") },
  { id: "libraries", label: msg("Libraries") },
  { id: "metadata", label: msg("Metadata") },
  { id: "shortcuts", label: msg("Shortcuts") },
  { id: "data", label: msg("Data & backup") },
  { id: "about", label: msg("About") },
] as const;

export const LIBRARY_KINDS: { value: LibraryKind; label: string }[] = [
  { value: "movies", label: msg("Movies") },
  { value: "tv", label: msg("TV shows") },
  { value: "anime", label: msg("Anime") },
  { value: "music", label: msg("Music") },
  { value: "home_videos", label: msg("Home videos") },
  { value: "other", label: msg("Other videos") },
];

/** Comma separated language codes ⇄ array. */
const toList = (s: string) => s.split(",").map((x) => x.trim()).filter(Boolean);

/** A translated sentence with elements (links, code) in place of its `{name}` placeholders. */
function fill(text: string, parts: Record<string, React.ReactNode>): React.ReactNode[] {
  return text.split(/\{(\w+)\}/g).map((s, i) => (i % 2 ? <Fragment key={i}>{parts[s]}</Fragment> : s));
}

/** The translated label of a library type. */
const kindLabel = (kind: LibraryKind) => {
  const label = LIBRARY_KINDS.find((k) => k.value === kind)?.label;
  return label ? t(label) : "";
};

export function SettingsPage() {
  const { tab = "interface" } = useParams();
  const settings = useSettings((s) => s.settings);
  const error = useSettings((s) => s.error);
  // The tabs scroll sideways on a phone: the open one in view.
  const tabs = useRef<HTMLElement>(null);
  useEffect(() => {
    const nav = tabs.current;
    const open = nav?.querySelector<HTMLElement>('[aria-current="page"]');
    if (nav && open) nav.scrollLeft = open.offsetLeft - nav.offsetLeft - (nav.clientWidth - open.offsetWidth) / 2;
  }, [tab]);
  return (
    <>
      <PageHeader title={t("Settings")} />
      <div className="flex gap-10 phone:flex-col phone:gap-4">
        <nav ref={tabs} aria-label={t("Settings sections")} className="flex w-48 shrink-0 flex-col gap-0.5 phone:-mx-4 phone:w-auto phone:flex-row phone:overflow-x-auto phone:px-4 phone:[scrollbar-width:none]">
          {SETTINGS_TABS.filter((item) => item.id !== "shortcuts" || !isAndroid()).map((item) => (
            <NavLink
              key={item.id}
              to={`/settings/${item.id}`}
              className={() =>
                clsx(
                  "rounded-lg px-3 py-2 text-sm font-medium whitespace-nowrap transition-colors",
                  tab === item.id ? "bg-surface-2 text-fg" : "text-muted hover:bg-surface-2/60 hover:text-fg",
                )
              }
            >
              {t(item.label)}
            </NavLink>
          ))}
        </nav>
        <div className="max-w-3xl min-w-0 flex-1 phone:w-full animate-fade-up" key={tab}>
          {!settings ? (
            error ? (
              <ErrorState error={error} onRetry={() => useSettings.getState().load()} />
            ) : (
              <p className="text-sm text-muted">{t("Loading…")}</p>
            )
          ) : tab === "interface" ? (
            <InterfaceTab s={settings} />
          ) : tab === "playback" ? (
            <PlaybackTab s={settings} />
          ) : tab === "subtitles" ? (
            <SubtitlesTab s={settings} />
          ) : tab === "streams" ? (
            <>
              <Group title={t("Streaming services")}>
                <StreamConnections />
              </Group>
              <Group title={t("Watch history")}>
                <WatchAccounts />
              </Group>
            </>
          ) : tab === "pages" ? (
            <CustomPages />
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
  const { order, visible } = homeLayout(s.interface);
  const update = useSettings((x) => x.update);
  return (
    <>
    <Group title={t("Appearance")}>
      <Profiles />
      <Field label={t("Language")} description={t("The language of menus, buttons and messages. Titles and descriptions come from your files and metadata providers.")}>
        <Select
          label={t("Language")}
          value={s.interface.language}
          onChange={(v) => update((d) => void (d.interface.language = v))}
          options={[
            { value: "en", label: "English" },
            { value: "sv", label: "Svenska" },
          ]}
        />
      </Field>
      <Field label={t("Theme")}>
        <Select
          label={t("Theme")}
          value={s.interface.theme}
          onChange={(v) => update((d) => void (d.interface.theme = v))}
          options={[
            { value: "dark", label: t("Dark") },
            { value: "light", label: t("Light") },
            { value: "system", label: t("Follow system") },
          ]}
        />
      </Field>
      {isTv() && <PairPhone />}
      <Field label={t("Poster size")} description={t("Size of artwork in library grids.")}>
        <Select
          label={t("Poster size")}
          value={s.interface.poster_size}
          onChange={(v) => update((d) => void (d.interface.poster_size = v))}
          options={[
            { value: "small", label: t("Small") },
            { value: "medium", label: t("Medium") },
            { value: "large", label: t("Large") },
          ]}
        />
      </Field>
      <Toggle
        label={t("Separate tabs in Streams")}
        description={t("Turn off to browse movies, TV shows and anime in one list.")}
        checked={s.interface.separate_stream_tabs}
        onChange={(v) => update((d) => void (d.interface.separate_stream_tabs = v))}
      />
      <Toggle
        label={t("Hide spoilers")}
        description={t("Hide pictures and plot summaries for episodes you haven't finished.")}
        checked={s.interface.hide_spoilers}
        onChange={(v) => update((d) => void (d.interface.hide_spoilers = v))}
      />
      {isTv() && <Toggle
        label={t("Watch Next on the TV home screen")}
        description={t("Show titles and progress from this profile to everyone who uses this TV. The launcher decides which programmes appear.")}
        checked={s.interface.tv_watch_next}
        onChange={(v) => update((d) => void (d.interface.tv_watch_next = v))}
      />}
      {isTv() && <Toggle
        label={t("Preview on focus")}
        description={t("Pause on a poster to see details. Local videos can show a short silent clip. Streams only show artwork.")}
        checked={s.interface.tv_previews}
        onChange={(v) => update((d) => void (d.interface.tv_previews = v))}
      />}
      <Toggle
        label={t("Reduce motion")}
        description={t("Turn off transitions and animations.")}
        checked={s.interface.reduce_motion}
        onChange={(v) => update((d) => void (d.interface.reduce_motion = v))}
      />
    </Group>
    <Group title={t("Home sections")}>
      <p className="py-3 text-xs leading-relaxed text-muted">{t("Choose sections and move them into the order you want. Hidden sections keep their place.")}</p>
      {order.map((key, index) => {
        const label = t(homeLabels[key]);
        const change = (action: boolean | "up" | "down") =>
          void update(d => changeHomeSection(d.interface, key, action));
        return <div key={key} className="flex items-center gap-2">
          <div className="min-w-0 flex-1"><Toggle label={label} checked={visible.has(key)} onChange={change} /></div>
          <div className="flex shrink-0">
            <IconButton icon={ArrowUp} disabled={index === 0} label={t("Move up · {section}", { section: label })} onClick={() => change("up")} />
            <IconButton icon={ArrowDown} disabled={index === order.length - 1} label={t("Move down · {section}", { section: label })} onClick={() => change("down")} />
          </div>
        </div>;
      })}
    </Group>
    </>
  );
}

function PlaybackTab({ s }: { s: AppSettings }) {
  const update = useSettings((x) => x.update);
  const p = s.playback;
  const [budget, setBudget] = useState(mobileBudget);
  return (
    <>
      <Group title={t("Video")}>
        <Field label={t("Hardware decoding")} description={isAndroid() ? t("Uses the decoders of the device, falling back to software when they do not support a file.") : t("Uses D3D11VA on Windows, VA-API/NVDEC on Linux and VideoToolbox on macOS, falling back to software when a file or driver is not supported.")}>
          <Select
            label={t("Hardware decoding")}
            value={p.hardware_decoding}
            onChange={(v) => update((d) => void (d.playback.hardware_decoding = v))}
            options={[
              { value: "auto-safe", label: t("Automatic (recommended)") },
              { value: "auto", label: t("Automatic, all decoders") },
              { value: "no", label: t("Off (software)") },
            ]}
          />
        </Field>
        {/* Android has one place for the film: the app itself. */}
        {!isAndroid() && <Field label={t("Video display")} description={t("Embedded playback is experimental on Windows and Linux. On Wayland and X11, video appears on the Now playing page. macOS uses a separate window.")}>
          <Select
            label={t("Video display")}
            value={p.video_surface}
            onChange={(v) => update((d) => void (d.playback.video_surface = v))}
            options={[
              { value: "window", label: t("Player window") },
              { value: "embedded", label: t("Embedded (experimental)") },
            ]}
          />
        </Field>}
      </Group>
      <Group title={t("Defaults")}>
        <Toggle
          label={t("Skip intros automatically")}
          description={t("Only skip marked intros. Estimated jumps and credits always require a press.")}
          checked={p.auto_skip_intro}
          onChange={(v) => update((d) => void (d.playback.auto_skip_intro = v))}
        />
        <Toggle
          label={t("Autoplay the next streamed episode")}
          description={t("Choose a similar source when an episode ends, including across seasons.")}
          checked={p.autoplay_stream_episodes}
          onChange={(v) => update((d) => void (d.playback.autoplay_stream_episodes = v))}
        />
        {p.autoplay_stream_episodes && <Toggle
          label={t("Preload the next episode")}
          description={t("Look for the next episode in the last 90 seconds. Torrent playback can use extra data to buffer the next file.")}
          checked={p.preload_stream_episodes}
          onChange={(v) => update((d) => void (d.playback.preload_stream_episodes = v))}
        />}
        {isAndroid() && p.autoplay_stream_episodes && p.preload_stream_episodes &&
          <Field label={t("Preload on mobile data")} description={t("Torrent target per preload. Metadata and in-flight pieces can use additional data.")}>
            <Select<MobileBudget> label={t("Preload on mobile data")} value={budget}
              onChange={(v) => { setMobileBudget(v); setBudget(v); }}
              options={[
                { value: "off", label: t("Wi-Fi only") },
                { value: "metadata", label: t("Source lookup only") },
                { value: "2", label: "2 MiB" }, { value: "8", label: "8 MiB" },
              ]} />
          </Field>}
        <Field label={t("Volume")} description={t("Starting volume for new players (0–150).")}>
          <LazyInput label={t("Default volume")} type="number" min={0} max={150} className="w-24" value={String(p.default_volume)} onCommit={(v) => update((d) => void (d.playback.default_volume = Math.round(Number(v))))} />
        </Field>
        <Field label={t("Listening mode")} description={t("Bring voices forward or reduce sudden changes in volume on this device.")}>
          <AudioMode />
        </Field>
        <Field label={t("Seek step")} description={t("Seconds skipped by the arrow keys.")}>
          <LazyInput label={t("Seek step")} type="number" min={1} max={600} className="w-24" value={String(p.seek_step_seconds)} onCommit={(v) => update((d) => void (d.playback.seek_step_seconds = Number(v)))} />
        </Field>
        <Field label={t("Preferred audio languages")} description={t("ISO codes in order of preference, e.g. sv, en.")}>
          <LazyInput label={t("Preferred audio languages")} className="w-56" value={p.audio_languages.join(", ")} onCommit={(v) => update((d) => void (d.playback.audio_languages = toList(v)))} />
        </Field>
      </Group>
      {isTv() && <Group title={t("TV output")}>
        <Toggle label={t("Match frame rate")} checked={p.tv_match_frame_rate}
          description={t("Ask Android 11 or later to match the video when the TV can switch seamlessly.")}
          onChange={v => update(d => void (d.playback.tv_match_frame_rate = v))} />
        <Toggle label={t("Match HDR")} checked={p.tv_match_hdr}
          description={t("Use HDR10 or HLG on compatible 10-bit displays. Restart Kinora if you enable this during playback.")}
          onChange={v => update(d => void (d.playback.tv_match_hdr = v))} />
        <Toggle label={t("Surround sound")} checked={p.tv_surround}
          description={t("Play up to 7.1 channels as PCM when supported. Switch off to use stereo.")}
          onChange={v => update(d => void (d.playback.tv_surround = v))} />
      </Group>}
      <Group title={t("Chromecast")}>
        <Field label={t("Kinora Web Receiver app ID")} description={t("Optional. Only enter an ID you trust. Its app receives the title, public artwork and a temporary video link. Leave blank for the standard receiver.")}>
          <LazyInput label={t("Kinora Web Receiver app ID")} className="w-44 font-mono" autoComplete="off" autoCapitalize="characters"
            value={p.cast_receiver_id} placeholder={t("Standard receiver")} spellCheck={false}
            onCommit={raw => {
              const value = raw.trim().toUpperCase();
              if (value && !/^[0-9A-F]{8}$/.test(value)) {
                toast.error(t("Enter eight hexadecimal characters or leave the field blank."));
                return;
              }
              void update(d => { d.playback.cast_receiver_id = value === "CC1AD845" ? "" : value; });
            }} />
        </Field>
      </Group>
      <Group title={t("One-tap playback in Streams")}>
        <PlayPreferencesPanel />
      </Group>
      <Group title={t("Resume and watched state")}>
        <Field label={t("Resume after")} description={t("Offer to resume once at least this share of a file was played (%).")}>
          <LazyInput label={t("Resume threshold")} type="number" min={0} max={50} className="w-24" value={String(p.resume_threshold_percent)} onCommit={(v) => update((d) => void (d.playback.resume_threshold_percent = Number(v)))} />
        </Field>
        <Field label={t("Mark watched at")} description={t("Count a file as watched past this share (%).")}>
          <LazyInput label={t("Watched threshold")} type="number" min={50} max={100} className="w-24" value={String(p.watched_threshold_percent)} onCommit={(v) => update((d) => void (d.playback.watched_threshold_percent = Number(v)))} />
        </Field>
      </Group>
    </>
  );
}

function SubtitlesTab({ s }: { s: AppSettings }) {
  const update = useSettings((x) => x.update);
  const sub = s.subtitles;
  const { data, error } = useLoad(backend.listPlugins, []);
  const providers = subtitleProviders(data ?? [], null);
  const select = (ids: string[] | null) => update(d => void (d.subtitles.providers = ids));
  return (
    <>
      <Group title={t("Selection")}>
        <Field label={t("Preferred languages")} description={t("Kinora tries each language in order.")}>
          <SubtitleLanguages values={sub.languages} onChange={(languages) => update((d) => void (d.subtitles.languages = languages))} />
        </Field>
        <Toggle label={t("Select subtitles automatically")} description={t("Pick a track in a preferred language when a file starts. External .srt/.ass files next to a video are always found.")} checked={sub.auto_select} onChange={(v) => update((d) => void (d.subtitles.auto_select = v))} />
      </Group>
      <Group title={t("Online subtitles")}>
        <Toggle label={t("Search all enabled providers")} description={t("When you open Find subtitles, selected plugins can receive the title, episode, preferred languages and file name.")}
          checked={sub.providers == null} onChange={v => select(v ? null : [])} />
        {error && <p role="alert" className="py-2 text-sm text-danger">{t("Could not read the current title or providers.")}</p>}
        {data && !providers.length && <p className="py-2 text-sm text-muted">{t("Enable a subtitle or stream provider in Plugins first.")}</p>}
        {providers.map(p => <Toggle key={p.id} label={p.name} checked={sub.providers == null || sub.providers.includes(p.id)}
          onChange={v => {
            const ids = new Set(sub.providers ?? providers.map(p => p.id));
            if (v) ids.add(p.id);
            else ids.delete(p.id);
            void select([...ids]);
          }} />)}
        <Field label={t("Translate to Swedish")} description={t("Optional LibreTranslate address. Kinora asks before sending subtitle text. Leave empty to turn off translation.")}>
          <LazyInput label={t("LibreTranslate address")} type="url" className="w-56 max-w-full" value={sub.translation_endpoint}
            placeholder="https://…/translate" onCommit={v => update(d => void (d.subtitles.translation_endpoint = v.trim()))} />
        </Field>
      </Group>
      <Group title={t("Style")}>
        <div className="relative my-2 h-36 overflow-hidden rounded-xl border border-line bg-linear-to-br from-slate-400 via-slate-600 to-slate-900">
          <div className="absolute inset-x-0 flex justify-center px-2" style={{
            top: sub.position + "%", transform: "translateY(-" + sub.position + "%)",
          }}>
            <span className="rounded px-2 text-center" style={{
              fontFamily: sub.font, fontSize: sub.font_scale + "rem", color: sub.color,
              backgroundColor: sub.background_color + Math.round(sub.background_opacity * 255 / 100).toString(16).padStart(2, "0"),
              textShadow: "0 1px 2px " + sub.border_color + ", 0 0 2px " + sub.border_color,
            }}>{t("Subtitle preview")}</span>
          </div>
        </div>
        <Field label={t("Size")} description={t("Scale relative to the default size.")}>
          <LazyInput label={t("Subtitle scale")} type="number" step={0.1} min={0.3} max={3} className="w-24" value={String(sub.font_scale)} onCommit={(v) => update((d) => void (d.subtitles.font_scale = Number(v)))} />
        </Field>
        <Field label={t("Font")}>
          <Select label={t("Subtitle font")} value={sub.font}
            options={[...new Set(["sans-serif", "serif", "monospace", "Roboto", "Noto Sans", "Arial", "Verdana", sub.font])]
              .map((value) => ({ value, label: value }))}
            onChange={(v) => update((d) => void (d.subtitles.font = v))} />
        </Field>
        <Field label={t("Colours")} description={t("Text and outline.")}>
          <div className="flex gap-2">
            <input type="color" aria-label={t("Subtitle colour")} value={sub.color} onChange={(e) => update((d) => void (d.subtitles.color = e.target.value.toUpperCase()))} className="h-9 w-12 cursor-pointer rounded-lg border border-line bg-surface-2" />
            <input type="color" aria-label={t("Subtitle outline colour")} value={sub.border_color} onChange={(e) => update((d) => void (d.subtitles.border_color = e.target.value.toUpperCase()))} className="h-9 w-12 cursor-pointer rounded-lg border border-line bg-surface-2" />
          </div>
        </Field>
        <Field label={t("Background")}>
          <div className="flex items-center gap-2">
            <input type="color" aria-label={t("Subtitle background colour")} value={sub.background_color}
              onChange={e => update(d => { d.subtitles.background_color = e.target.value.toUpperCase(); })}
              className="h-9 w-12 cursor-pointer rounded-lg border border-line bg-surface-2" />
            <Select label={t("Background opacity")} value={String(sub.background_opacity)}
              onChange={value => update(d => { d.subtitles.background_opacity = Number(value); })}
              options={[0, 25, 50, 75, 100].map(v => ({ value: String(v), label: v ? v + " %" : t("Transparent") }))} />
          </div>
        </Field>
        <Field label={t("Position")} description={t("The second subtitle appears on the opposite edge. Choose it in the player.")}>
          <Select label={t("Subtitle position")} value={String(sub.position)}
            onChange={value => update(d => { d.subtitles.position = Number(value); })}
            options={[
              { value: "0", label: t("Top") }, { value: "15", label: t("Below the top") },
              { value: "85", label: t("Above the bottom") }, { value: "100", label: t("Bottom") },
            ]} />
        </Field>
      </Group>
      <p className="text-xs text-muted">{t("Style applies to text subtitles on this device. Picture subtitles keep their original appearance.")}</p>
    </>
  );
}

const RESCAN_OPTIONS = [
  { value: "0", label: msg("Never") },
  { value: "15", label: msg("Every 15 minutes") },
  { value: "60", label: msg("Every hour") },
  { value: "360", label: msg("Every 6 hours") },
  { value: "1440", label: msg("Once a day") },
];

function ScanOptionsGroup() {
  const lib = useSettings((x) => x.settings?.library);
  const update = useSettings((x) => x.update);
  if (!lib) return null;
  const rescan = String(lib.network_rescan_minutes);
  const known = RESCAN_OPTIONS.some((o) => o.value === rescan);
  const options = [
    ...RESCAN_OPTIONS.map((o) => ({ ...o, label: t(o.label) })),
    ...(known ? [] : [{ value: rescan, label: t("Every {n} minutes", { n: rescan }) }]),
  ];
  return (
    <Group title={t("Scanning")}>
      <Toggle label={t("Watch folders")} description={t("Update libraries when files change on local disks.")} checked={lib.watch_folders} onChange={(v) => update((d) => void (d.library.watch_folders = v))} />
      <Toggle label={t("Scan at start-up")} description={t("Look for new and changed files in every library when Kinora starts.")} checked={lib.scan_on_startup} onChange={(v) => update((d) => void (d.library.scan_on_startup = v))} />
      <Toggle label={t("Generate thumbnails")} description={t("Take a still frame from videos that have no artwork.")} checked={lib.generate_thumbnails} onChange={(v) => update((d) => void (d.library.generate_thumbnails = v))} />
      <Field label={t("Rescan network folders")} description={t("Network shares do not report changes, so libraries with folders on them are rescanned on a schedule. While a share is offline its items stay, marked missing.")}>
        <Select label={t("Rescan network folders")} value={rescan} onChange={(v) => update((d) => void (d.library.network_rescan_minutes = Number(v)))} options={options} />
      </Field>
    </Group>
  );
}

function LibrariesTab() {
  const { libraries, loaded, error, refresh, create, remove, addFolder, removeFolder } = useLibraries();
  const { running, lastReport, scan, cancel } = useScans();
  const online = useSettings((x) => x.settings?.metadata.online_lookup ?? false);
  const [name, setName] = useState("");
  const [kind, setKind] = useState<LibraryKind>("movies");
  const add = async () => {
    const lib = await create(name || kindLabel(kind), kind);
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
        <h2 className="mb-3 text-sm font-semibold">{t("Add a library")}</h2>
        <div className="flex gap-3 phone:flex-wrap">
          <TextInput aria-label={t("Library name")} placeholder={t("Name (optional)")} value={name} onChange={(e) => setName(e.target.value)} className="min-w-0 flex-1 phone:basis-full" />
          <Select label={t("Library type")} value={kind} onChange={setKind} options={LIBRARY_KINDS.map((k) => ({ ...k, label: t(k.label) }))} />
          <Button variant="primary" icon={Plus} onClick={() => void add()}>{t("Add")}</Button>
        </div>
        <p className="mt-2 text-xs text-muted">
          {t("The type decides how files are identified and where metadata comes from.")}{" "}
          {fill(t("Folders on network shares are added from the {page} page."), {
            page: <Link to="/network" className="underline decoration-dotted hover:text-fg">{t("Network")}</Link>,
          })}
        </p>
      </Card>
      {!loaded && error ? (
        <ErrorState error={error} onRetry={refresh} />
      ) : libraries.length === 0 ? (
        <EmptyState icon={HardDrive} title={t("No libraries yet")}>{t("Add a library and choose the folders it should contain.")}</EmptyState>
      ) : (
        libraries.map((lib) => (
          <Card key={lib.id} className="mb-4">
            <div className="mb-3 flex items-center gap-3 phone:flex-wrap phone:gap-2">
              <div className="min-w-0 flex-1 phone:basis-full">
                <div className="font-semibold">{lib.name}</div>
                <div className="text-xs text-muted">{kindLabel(lib.kind)}</div>
              </div>
              {running[lib.id] ? (
                <Button icon={Square} onClick={() => void cancel(lib.id)}>{t("Stop scan")}</Button>
              ) : (
                <Button icon={RefreshCw} disabled={!lib.folders.length} onClick={() => void scan(lib.id)}>{t("Scan now")}</Button>
              )}
              <Button icon={FolderPlus} onClick={async () => { const f = await pickFolder(); if (f) await addFolder(lib.id, f); }}>{t("Add folder")}</Button>
              <Button
                variant="danger"
                icon={Trash2}
                onClick={() => {
                  if (window.confirm(t("Remove the library \"{name}\"? Your files are not touched.", { name: lib.name }))) void remove(lib.id);
                }}
              >
                {t("Remove")}
              </Button>
            </div>
            <ScanStatus progress={running[lib.id]} report={lastReport[lib.id]} lastScanned={lib.folders.map((f) => f.lastScannedAt ?? 0).reduce((a, b) => Math.max(a, b), 0)} />
            {!running[lib.id] && <MatchStatus libraryId={lib.id} online={online} />}
            {lib.folders.length === 0 ? (
              <p className="text-sm text-muted">{t("No folders yet.")}</p>
            ) : (
              <ul className="flex flex-col gap-1">
                {lib.folders.map((f) => (
                  <li key={f.id} className="flex items-center gap-3 rounded-lg bg-surface-2 px-3 py-2 text-sm">
                    {/^[a-z][a-z0-9+.-]+:\/\//i.test(f.path) ? <Server size={14} className="shrink-0 text-accent" aria-label={t("Network folder")} /> : <HardDrive size={14} className="shrink-0 text-faint" aria-hidden />}
                    <span className="flex-1 truncate font-mono text-xs">{f.path}</span>
                    <button type="button" aria-label={t("Remove {name}", { name: f.path })} className="text-muted hover:text-danger" onClick={() => void removeFolder(f.id)}>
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
  if (!online) return <p className="mb-3 text-xs text-muted">{t("Online metadata is off; titles come from file names.")}</p>;
  if (progress) {
    const pct = progress.total ? (progress.done / progress.total) * 100 : 0;
    return (
      <div className="mb-3" role="status" aria-label={t("Metadata lookup")}>
        <div className="mb-1.5 flex items-center justify-between gap-3 text-xs text-muted">
          <span className="truncate">{progress.total ? t("Looking up {name}", { name: progress.current }) : t("Preparing metadata lookup…")}</span>
          {progress.total > 0 && <span className="shrink-0 tabular-nums">{progress.done} / {progress.total}</span>}
          <button className="shrink-0 underline decoration-dotted hover:text-ink" onClick={() => void cancel(libraryId)}>{t("Stop")}</button>
        </div>
        <div className="h-1 overflow-hidden rounded-full bg-surface-3">
          <div className="accent-gradient h-full transition-[width]" style={{ width: `${pct}%` }} />
        </div>
      </div>
    );
  }
  return (
    <div className="mb-3 flex items-center gap-3 text-xs text-muted" role="status" aria-label={t("Metadata lookup")}>
      <span>{report ? t("Metadata: {summary}", { summary: summariseMatch(report) }) + (report.stopped ? ` · ${t("stopped: {reason}", { reason: report.stopped })}` : "") : t("Metadata is looked up after each scan.")}</span>
      <button className="underline decoration-dotted hover:text-ink" onClick={() => void match(libraryId, true)}>{t("Match unmatched items")}</button>
    </div>
  );
}

function ScanStatus({ progress, report, lastScanned }: { progress?: ScanProgress; report?: ScanReport; lastScanned: number }) {
  if (progress) {
    const pct = progress.total ? (progress.done / progress.total) * 100 : 0;
    return (
      <div className="mb-3" role="status">
        <div className="mb-1.5 flex justify-between text-xs text-muted">
          <span className="truncate">{progress.total ? t("Reading {name}", { name: progress.current.split(/[\\/]/).pop() ?? "" }) : t("Looking for files…")}</span>
          {progress.total > 0 && <span className="shrink-0 tabular-nums">{progress.done} / {progress.total}</span>}
        </div>
        <div className="h-1 overflow-hidden rounded-full bg-surface-3">
          <div className={progress.total ? "accent-gradient h-full transition-[width]" : "accent-gradient h-full w-1/3 animate-pulse"} style={progress.total ? { width: `${pct}%` } : undefined} />
        </div>
      </div>
    );
  }
  if (report) {
    const details = [
      ...report.errors.map(([p, e]) => `${p}: ${e}`),
      ...report.skipped.map((s) => `${s.path}: ${s.reason}`),
    ];
    return (
      <p className="mb-3 text-xs text-muted" role="status">
        {t("Last scan: {summary} · {seconds} s", { summary: summarise(report), seconds: (report.durationMs / 1000).toFixed(1) })}
        {details.length > 0 && <span title={details.join("\n")} className="ml-1 text-danger underline decoration-dotted">{t("details")}</span>}
      </p>
    );
  }
  if (lastScanned) return <p className="mb-3 text-xs text-muted">{t("Last scanned {when}", { when: relativeTime(lastScanned) })}</p>;
  return null;
}

function MetadataTab({ s }: { s: AppSettings }) {
  const update = useSettings((x) => x.update);
  const m = s.metadata;
  return (
    <Group title={t("Online metadata")}>
      <Toggle label={t("Look up metadata online")} description={t("Off keeps Kinora completely offline; files are still organised from their names.")} checked={m.online_lookup} onChange={(v) => update((d) => void (d.metadata.online_lookup = v))} />
      <Field label={t("Language")} description={t("BCP 47 tag, e.g. sv-SE or en-US.")}>
        <LazyInput label={t("Metadata language")} className="w-32" value={m.language} onCommit={(v) => update((d) => void (d.metadata.language = v || "en-US"))} />
      </Field>
      <Field label={t("TMDB API key")} description={t("Needed for movie and TV posters from The Movie Database. Free for personal use at themoviedb.org. Without it, TV metadata comes from TVmaze.")}>
        <LazyInput label={t("TMDB API key")} type="password" className="w-64" placeholder={t("Not set")} value={m.tmdb_api_key ?? ""} onCommit={(v) => update((d) => void (d.metadata.tmdb_api_key = v.trim() || null))} />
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
              <td className="py-2.5">{shortcutLabel(s)}</td>
              <td className="py-2.5 text-right">
                {s.keys.map((k) => (
                  <kbd key={k} className="ml-1.5 rounded-md border border-line bg-surface-2 px-2 py-0.5 font-mono text-xs">{keyLabel(k)}</kbd>
                ))}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      <p className="mt-3 text-xs text-muted">{t("When video plays in the player window, mpv's own keys (space, arrows, f, …) work there too.")}</p>
    </Card>
  );
}

function DataTab() {
  const { data: info, error, reload } = useLoad(backend.appInfo, []);
  return (
    <Group title={t("Your data")}>
      {error && <ErrorState error={error} onRetry={reload} />}
      <Field label={t("Data folder")} description={t("Database, artwork cache, logs, screenshots and backups. All of it belongs to you.")}>
        <span className="font-mono text-xs break-all text-muted">{info?.dataDir ?? "…"}</span>
      </Field>
      <Field label={t("Back up library")} description={t("Writes a consistent copy of the library database (watch history, resume points, libraries, settings).")}>
        <Button
          onClick={async () => {
            // Kinora's own folder on Android goes away with the app.
            const dest = isAndroid() ? await pickBackupDestination() : undefined;
            if (dest === null) return;
            try {
              toast.success(t("Backup written to {path}", { path: await backend.backupDatabase(dest) }));
            } catch (e) {
              toast.error((e as Error).message);
            }
          }}
        >
          {t("Back up now")}
        </Button>
      </Field>
      <RestoreField />
      <Field label={t("Export watch history")} description={t("Everything you have played, with dates and positions, as CSV (for spreadsheets) or JSON.")}>
        <Button
          onClick={async () => {
            const dest = await pickHistoryDestination();
            if (!dest) return;
            try {
              const n = await backend.exportHistory(dest);
              toast.success(tn(n, "{n} entry exported to {path}", "{n} entries exported to {path}", { path: dest }));
            } catch (e) {
              toast.error((e as Error).message);
            }
          }}
        >
          {t("Export…")}
        </Button>
      </Field>
    </Group>
  );
}

function RestoreField() {
  const { data: status, reload } = useLoad(backend.restoreStatus, []);
  const refresh = () => void reload();
  const choose = async () => {
    const path = await pickBackupFile();
    if (!path) return;
    if (!window.confirm(t("Replace your library with this backup when Kinora restarts? Your current library is kept in the backups folder."))) return;
    try {
      await backend.restoreDatabase(path);
      toast.success(t("The backup is checked and will be restored when Kinora restarts"));
    } catch (e) {
      toast.error((e as Error).message);
    }
    refresh();
  };
  return (
    <Field
      label={t("Restore from a backup")}
      description={
        status?.pending
          ? t("A checked backup replaces your library when Kinora restarts.")
          : status?.previousKeptAt
            ? t("A backup was restored at this start. Your previous library is kept at {path}.", { path: status.previousKeptAt })
            : t("Checks the backup first, then replaces your library at the next start. Your current library is kept in the backups folder.")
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
            {t("Cancel restore")}
          </Button>
          <Button variant="primary" onClick={() => void backend.restartApp()}>
            {t("Restart now")}
          </Button>
        </div>
      ) : (
        <Button onClick={() => void choose()}>{t("Restore…")}</Button>
      )}
    </Field>
  );
}

function SessionTimings({ info }: { info: AppInfo | null }) {
  useSyncExternalStore(subscribeHealth, healthRevision);
  const timings = startupTimes();
  const [preview, setPreview] = useState<ReturnType<typeof diagnosticSnapshot> | null>(null);
  const [saving, setSaving] = useState(false);
  async function saveReport() {
    if (!preview) return;
    setSaving(true);
    try {
      const destination = await pickDiagnosticsDestination();
      if (!destination || !startupTimes().active) return;
      await backend.exportDiagnostics(destination, preview);
      toast.success(t("Diagnostics saved"));
    } catch { toast.error(t("Choose a new JSON file in a writable folder.")); }
    finally { setSaving(false); }
  }
  const labels: Record<CastStage, string> = {
    connect: t("Connecting"),
    receiver: t("Opening receiver"),
    video: t("Preparing video"),
    subtitles: t("Preparing subtitles"),
    fallback: t("Compatibility retry"),
    load: t("Waiting for TV"),
  };
  return (
    <div className="mb-5">
      <Toggle label={t("Measure stream and Cast startup")}
        description={t("Keep the latest playback timeline and up to 20 successful startup times in memory. Turning this off clears all measurements.")}
        checked={timings.active} onChange={(on) => { setPreview(null); setMeasuring(on); }} />
      {timings.active && (
        <>
          <p className="mt-2 text-sm text-muted">{t("The report contains timings and error counts. The JSON file also includes the app version and platform. Nothing is sent.")}</p>
          <div className="mt-3">
            <Button onClick={() => setPreview(diagnosticSnapshot())}>{t("Review anonymous diagnostics…")}</Button>
          </div>
          {preview && <Dialog open title={t("Review anonymous diagnostics…")} onClose={() => setPreview(null)}>
            <Timeline points={preview.timeline ?? []} />
            <pre className="my-3 max-h-56 overflow-auto rounded-lg bg-black/20 p-3 text-xs" tabIndex={0}>
              {JSON.stringify({ version: info?.version, os: info?.os, arch: info?.arch, measurements: preview }, null, 2)}
            </pre>
            <div className="flex flex-wrap gap-2">
              <Button disabled={saving} onClick={() => void saveReport()}>{t("Save anonymous diagnostics…")}</Button>
              <Button onClick={async () => {
                try {
                  await navigator.clipboard.writeText(JSON.stringify(preview, null, 2));
                  toast.success(t("Timings copied"));
                } catch { toast.error(t("Could not copy timings")); }
              }}>{t("Copy anonymous timings")}</Button>
            </div>
          </Dialog>}
          <ol className="mt-2 max-h-56 overflow-y-auto text-sm tabular-nums">
            {castHistory().map((entry, i) => (
              <li className="border-t border-line py-2" key={`cast-${i}`}>
                <strong>{entry.route === "server" ? t("Cast via server") : t("Cast from this device")}</strong>
                <p>{t("Buffering periods: {count} · {seconds} s · Reconnects: {retries}", { count: entry.waits, seconds: (entry.waitMs / 1000).toFixed(1), retries: entry.retries })}</p>
                {entry.firstProgressMs != null && <p>{t("First reported progress: {ms} ms", { ms: entry.firstProgressMs })}</p>}
              </li>
            ))}
            {timings.samples.map(({ category, ms, stages }, i) => (
              <li className="border-t border-line py-2" key={i}>
                <div className="flex justify-between"><span>{category}</span><span>{ms} ms</span></div>
                {stages && (Object.keys(stages) as CastStage[]).map((stage) => (
                  <div className="flex justify-between gap-2 pl-3 text-xs text-muted" key={stage}>
                    <span>{labels[stage]}</span><span>{stages[stage]} ms</span>
                  </div>
                ))}
              </li>
            ))}
          </ol>
        </>
      )}
    </div>
  );
}

function AboutTab() {
  const { data: info, error, reload } = useLoad(backend.appInfo, []);
  return (
    <Card>
      {error && <ErrorState error={error} onRetry={reload} />}
      <div className="mb-5 flex items-center gap-4">
        <img src="/kinora.svg" alt="" className="size-14" />
        <div>
          <div className="font-display text-2xl font-semibold">Kinora</div>
          <div className="text-sm text-muted">
            {t("Version {version} · {os}/{arch} · schema {schema}", {
              version: info?.version ?? "…",
              os: info?.os ?? "",
              arch: info?.arch ?? "",
              schema: info?.schemaVersion ?? "…",
            })}
          </div>
        </div>
      </div>
      {hasAppUpdates() && <UpdateSettings />}
      <SessionTimings info={info} />
      <p className="text-sm leading-relaxed text-muted">
        {t("A local-first media center. Playback by libmpv, media analysis by FFmpeg. Licensed under the GNU GPL v3 or later.")}
      </p>
      <p className="mt-3 flex items-center gap-3 text-xs leading-relaxed text-faint">
        <a href="https://www.themoviedb.org" target="_blank" rel="noreferrer" className="shrink-0">
          <img src="/tmdb-attribution.svg" alt="TMDB" className="h-3" />
        </a>
        <span>{t("This product uses the TMDB API but is not endorsed or certified by TMDB.")}</span>
      </p>
      <p className="mt-2 text-xs leading-relaxed text-faint">
        {fill(t("TV data from {source}, licensed {license}."), {
          source: <a className="underline" href="https://www.tvmaze.com" target="_blank" rel="noreferrer">TVmaze</a>,
          license: <a className="underline" href="https://creativecommons.org/licenses/by-sa/4.0/" target="_blank" rel="noreferrer">CC BY-SA 4.0</a>,
        })}{" "}
        {fill(t("Music data from {source} (CC0) and the Cover Art Archive."), {
          source: <a className="underline" href="https://musicbrainz.org" target="_blank" rel="noreferrer">MusicBrainz</a>,
        })}{" "}
        {t("Metadata is cached locally and refreshed at most every two weeks.")}
      </p>
    </Card>
  );
}
