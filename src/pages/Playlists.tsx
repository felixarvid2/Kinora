import { useCallback, useEffect, useState } from "react";
import { Link, useNavigate, useParams } from "react-router";
import clsx from "clsx";
import { ArrowDown, ArrowUp, FileDown, FileUp, ListMusic, ListPlus, Pencil, Play, Plus, Sparkles, Trash2, X } from "lucide-react";
import { Button, EmptyState, IconButton, PageHeader } from "@/components/ui";
import { Artwork } from "@/components/Media";
import { ListDialog, Mosaic, describeRules } from "@/components/Lists";
import { backend, pickMediaFile, pickPlaylistDestination, pickPlaylistFile } from "@/services/backend";
import type { PlaylistEntry, PlaylistSummary, PlaylistView } from "@/types/api";
import { formatRuntime, subtitleOf } from "@/lib/items";
import { useScans } from "@/stores/scans";
import { toast } from "@/stores/toasts";
import { usePlayer } from "@/stores/player";
import { t, tn } from "@/i18n";

function totalTime(ms: number): string {
  if (!ms) return "";
  if (ms < 60000) return t("{s} s", { s: Math.round(ms / 1000) });
  const minutes = Math.round(ms / 60000);
  return minutes >= 60 ? t("{h} h {min} min", { h: Math.floor(minutes / 60), min: minutes % 60 }) : t("{min} min", { min: minutes });
}

const countLabel = (p: PlaylistSummary) =>
  [tn(p.entryCount, "{n} entry", "{n} entries"), totalTime(p.durationMs)].filter(Boolean).join(" · ");

export function PlaylistsPage() {
  const [list, setList] = useState<PlaylistSummary[] | null>(null);
  const [creating, setCreating] = useState(false);
  const revision = useScans((s) => s.revision);
  const navigate = useNavigate();
  const load = useCallback(() => backend.listPlaylists().then(setList).catch(() => setList([])), []);
  useEffect(() => {
    void load();
  }, [load, revision]);
  const importFile = async () => {
    const path = await pickPlaylistFile();
    if (!path) return;
    try {
      const p = await backend.importPlaylist(path);
      toast.success(tn(p.entryCount, "Imported {name} ({n} entry)", "Imported {name} ({n} entries)", { name: p.name }));
      if (p.skipped === 0 && p.truncated) toast.info(t("The file was longer than the import reads; the rest was left out"));
      else if (p.skipped > 0) {
        toast.info(tn(p.skipped, "{n} line was left out (unsupported, unsafe or over the limit)", "{n} lines were left out (unsupported, unsafe or over the limit)"));
      }
      navigate(`/playlists/${p.id}`);
    } catch (e) {
      toast.error((e as Error).message);
    }
  };
  return (
    <>
      <PageHeader
        title={t("Playlists")}
        subtitle={t("Queues for an evening, a party or a long drive.")}
        actions={
          <>
            <Button icon={FileUp} onClick={() => void importFile()}>{t("Import M3U")}</Button>
            <Button variant="primary" icon={Plus} onClick={() => setCreating(true)}>{t("New playlist")}</Button>
          </>
        }
      />
      {list && list.length === 0 && (
        <EmptyState icon={ListMusic} title={t("No playlists yet")} action={<Button icon={Plus} onClick={() => setCreating(true)}>{t("New playlist")}</Button>}>
          {t("A playlist can mix episodes, films, tracks and files outside your library. Smart playlists fill themselves from rules, like “the 50 most recently added tracks”.")}
        </EmptyState>
      )}
      {list && list.length > 0 && (
        <div className="grid gap-x-5 gap-y-7" style={{ gridTemplateColumns: "repeat(auto-fill, minmax(180px, 1fr))" }}>
          {list.map((p) => (
            <Link key={p.id} to={`/playlists/${p.id}`} className="group block min-w-0 rounded-xl focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent">
              <Mosaic name={p.name} posters={[]} icon={p.kind === "smart" ? Sparkles : ListMusic} />
              <div className="mt-2.5 flex items-center gap-1.5 truncate text-sm font-medium">
                {p.kind === "smart" && <Sparkles size={13} className="shrink-0 text-accent" aria-label={t("Smart playlist")} />}
                <span className="truncate">{p.name}</span>
              </div>
              <div className="truncate text-xs text-muted">{countLabel(p)}</div>
            </Link>
          ))}
        </div>
      )}
      <ListDialog
        open={creating}
        noun="playlist"
        onClose={() => setCreating(false)}
        onSave={async ({ name, rules }) => {
          const p = await backend.createPlaylist(name, rules);
          setCreating(false);
          navigate(`/playlists/${p.id}`);
        }}
      />
    </>
  );
}

export function PlaylistDetailPage() {
  const id = Number(useParams().id);
  const [view, setView] = useState<PlaylistView | null>(null);
  const [missing, setMissing] = useState(false);
  const [editing, setEditing] = useState(false);
  const revision = useScans((s) => s.revision);
  const navigate = useNavigate();
  const load = useCallback(
    () =>
      backend
        .playlist(id)
        .then((v) => {
          setView(v);
          setMissing(false);
        })
        .catch(() => setMissing(true)),
    [id],
  );
  useEffect(() => {
    void load();
  }, [load, revision]);

  if (missing) {
    return (
      <EmptyState page icon={ListMusic} title={t("Playlist not found")} action={<Button onClick={() => navigate("/playlists")}>{t("All playlists")}</Button>}>
        {t("It may have been deleted.")}
      </EmptyState>
    );
  }
  if (!view) return null;
  const p = view.playlist;
  const smart = p.kind === "smart";
  const play = async (start = 0) => {
    if (await usePlayer.getState().playPlaylist(p.id, start)) navigate("/player");
  };
  const act = async (f: () => Promise<unknown>) => {
    try {
      await f();
      await load();
    } catch (e) {
      toast.error((e as Error).message);
    }
  };
  const exportFile = async () => {
    const path = await pickPlaylistDestination(p.name);
    if (!path) return;
    try {
      const n = await backend.exportPlaylist(p.id, path);
      toast.success(tn(n, "Saved {n} entry to {file}", "Saved {n} entries to {file}", { file: path.split(/[\\/]/).pop() ?? path }));
    } catch (e) {
      toast.error((e as Error).message);
    }
  };
  const addFile = async () => {
    const location = await pickMediaFile();
    if (location) await act(() => backend.addLocationsToPlaylist(p.id, [{ location }]));
  };
  const itemIds = view.entries.flatMap((e) => (e.item ? [e.item.id] : []));
  return (
    <>
      <PageHeader
        title={p.name}
        subtitle={[smart ? t("Smart: {rules}", { rules: describeRules(p.rules) }) : null, countLabel(p)].filter(Boolean).join(" · ")}
        actions={
          <>
            <Button variant="primary" icon={Play} disabled={!view.entries.length} onClick={() => void play()}>{t("Play")}</Button>
            <IconButton icon={ListPlus} label={t("Add all to queue")} disabled={!itemIds.length} onClick={() => void usePlayer.getState().enqueue(itemIds, false)} />
            {!smart && <IconButton icon={Plus} label={t("Add a file or URL")} onClick={() => void addFile()} />}
            <IconButton icon={FileDown} label={t("Export as M3U")} disabled={!view.entries.length} onClick={() => void exportFile()} />
            <IconButton icon={Pencil} label={t("Edit playlist")} onClick={() => setEditing(true)} />
            <IconButton
              icon={Trash2}
              label={t("Delete playlist")}
              onClick={async () => {
                if (!window.confirm(t("Delete the playlist “{name}”? Your media is not touched.", { name: p.name }))) return;
                await backend.deletePlaylist(p.id);
                toast.info(t("Deleted {name}", { name: p.name }));
                navigate("/playlists");
              }}
            />
          </>
        }
      />
      {p.entryCount > view.entries.length && view.entries.length > 0 && (
        <p role="note" className="mb-5 text-sm text-muted">
          {t("Only the first {n} of {total} entries are listed and played. Narrow the rules to include the rest.", { n: view.entries.length, total: p.entryCount })}
        </p>
      )}
      {view.entries.length === 0 ? (
        <EmptyState icon={ListMusic} title={smart ? t("Nothing matches these rules") : t("This playlist is empty")}>
          {smart ? t("Edit the rules, or add more to your libraries.") : t("Add episodes, films, albums or tracks from their pages, or add a file with the + button.")}
        </EmptyState>
      ) : (
        <ol aria-label={t("Playlist entries")} className="divide-y divide-line overflow-hidden rounded-2xl border border-line bg-surface">
          {view.entries.map((e, i) => (
            <EntryRow
              key={e.id ?? `s${i}`}
              entry={e}
              index={i}
              last={i === view.entries.length - 1}
              editable={!smart}
              onPlay={() => void play(i)}
              onMove={(to) => void act(() => backend.movePlaylistEntry(p.id, e.id!, to))}
              onRemove={() => void act(() => backend.removePlaylistEntry(p.id, e.id!))}
            />
          ))}
        </ol>
      )}
      <ListDialog
        open={editing}
        noun="playlist"
        initial={{ name: p.name, rules: p.rules }}
        onClose={() => setEditing(false)}
        onSave={async ({ name, rules }) => {
          await backend.updatePlaylist(p.id, name, rules);
          setEditing(false);
          void load();
        }}
      />
    </>
  );
}

function EntryRow({
  entry,
  index,
  last,
  editable,
  onPlay,
  onMove,
  onRemove,
}: {
  entry: PlaylistEntry;
  index: number;
  last: boolean;
  editable: boolean;
  onPlay: () => void;
  onMove: (to: number) => void;
  onRemove: () => void;
}) {
  const item = entry.item;
  const unavailable = item ? item.missing : false;
  return (
    <li className={clsx("group flex items-center gap-4 px-4 py-2.5 transition-colors hover:bg-surface-2", unavailable && "opacity-50")}>
      <span className="w-6 text-right text-xs text-faint tabular-nums">{index + 1}</span>
      <button type="button" aria-label={t("Play {title}", { title: entry.title })} onClick={onPlay} className="relative w-10 shrink-0 overflow-hidden rounded-md">
        {item ? (
          <Artwork item={item} shape={item.kind === "track" || item.kind === "album" ? "square" : "poster"} className="w-10 rounded-md" />
        ) : (
          <div className="flex aspect-square w-10 items-center justify-center rounded-md bg-surface-3 text-muted">
            <ListMusic size={16} />
          </div>
        )}
        <span className="absolute inset-0 flex items-center justify-center bg-black/55 text-white opacity-0 transition-opacity group-hover:opacity-100">
          <Play size={14} fill="currentColor" />
        </span>
      </button>
      <div className="min-w-0 flex-1">
        {item ? (
          <Link to={`/item/${item.id}`} className="block truncate text-sm font-medium hover:underline">{entry.title}</Link>
        ) : (
          <div className="truncate text-sm font-medium">{entry.title}</div>
        )}
        <div className="truncate text-xs text-muted">{item ? subtitleOf(item) : entry.location}</div>
      </div>
      <span className="text-xs text-muted tabular-nums">{item?.runtimeMs ? formatRuntime(item.runtimeMs, item.kind) : ""}</span>
      {editable && (
        <div className="flex opacity-0 transition-opacity group-focus-within:opacity-100 group-hover:opacity-100">
          <IconButton icon={ArrowUp} label={t("Move up")} size={15} disabled={index === 0} onClick={() => onMove(index - 1)} />
          <IconButton icon={ArrowDown} label={t("Move down")} size={15} disabled={last} onClick={() => onMove(index + 1)} />
          <IconButton icon={X} label={t("Remove from playlist")} size={15} onClick={onRemove} />
        </div>
      )}
    </li>
  );
}
