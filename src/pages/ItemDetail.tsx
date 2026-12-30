import { useCallback, useEffect, useState } from "react";
import { Link, useNavigate, useParams } from "react-router";
import clsx from "clsx";
import { Check, ChevronRight, Combine, FolderInput, Split, Circle, CircleCheck, FileVideo, FolderOpen, Heart, ImagePlus, ListEnd, ListStart, Lock, Pencil, Play, RefreshCw, RotateCcw, Search, Star, TriangleAlert, Undo2 } from "lucide-react";
import { Artwork, MediaGrid } from "@/components/Media";
import { FollowShow, showCount } from "@/components/FollowShow";
import { libraryShow } from "@/services/seriesCalendar";
import { refreshLibraryEpisode } from "@/services/followedShows";
import { useSettings } from "@/stores/settings";
import { Dialog } from "@/components/Dialog";
import { AddToListMenu } from "@/components/Lists";
import { PluginActions } from "@/components/PluginActions";
import { PersonAvatar, roleLabel } from "@/pages/Person";
import { Button, EmptyState, ErrorState, IconButton, Section, TextInput } from "@/components/ui";
import { artUrl, backend, pickImageFile } from "@/services/backend";
import type { ArtworkChoices, Candidate, FileDetail, ImageCandidate, ItemDetail, ItemEdit, ItemSummary, PickableArt } from "@/types/api";
import { episodeCode, formatBitrate, formatBytes, formatRuntime, hueOf, isPlayable, progressOf, resolutionLabel } from "@/lib/items";
import { formatTime, languageName } from "@/lib/format";
import { useScans } from "@/stores/scans";
import { toast } from "@/stores/toasts";
import { isMissing } from "@/hooks/useLoad";
import { usePlayItem } from "@/hooks/usePlayItem";
import { isActive, usePlayer } from "@/stores/player";
import { msg, t, tn } from "@/i18n";

export function ItemDetailPage() {
  const id = Number(useParams().id);
  const [item, setItem] = useState<ItemDetail | null>(null);
  const [children, setChildren] = useState<ItemSummary[]>([]);
  const [error, setError] = useState<Error | null>(null);
  const [organising, setOrganising] = useState<"merge" | "move" | null>(null);
  const [pickingArt, setPickingArt] = useState(false);
  const [editing, setEditing] = useState(false);
  const [fixing, setFixing] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const revision = useScans((s) => s.revision);
  const hideSpoilers = useSettings(s => s.settings?.interface.hide_spoilers);
  const location = usePlayer((p) => p.snapshot?.location);
  const playing = usePlayer((p) => isActive(p.snapshot));
  const play = usePlayItem();
  const navigate = useNavigate();

  const load = useCallback(async () => {
    try {
      const d = await backend.itemDetail(id);
      setItem(d);
      setError(null);
      setChildren(
        ["show", "season", "artist", "album"].includes(d.kind)
          ? await backend.listItems({ parentId: id, sort: d.kind === "artist" ? "year" : "number", limit: 2000 })
          : [],
      );
    } catch (e) {
      setError(e as Error);
    }
  }, [id]);

  // Reload after scans and when playback starts or stops (watched state and resume points change).
  useEffect(() => {
    void load();
  }, [load, revision, location]);

  if (isMissing(error)) {
    return (
      <EmptyState page icon={TriangleAlert} title={t("Item not available")} action={<Button onClick={() => navigate(-1)}>{t("Back")}</Button>}>
        {error!.message}
      </EmptyState>
    );
  }
  if (error) return <ErrorState page error={error} onRetry={load} />;
  if (!item) return <div className="h-80 animate-pulse rounded-3xl bg-surface-2" aria-busy />;

  const mutate = async (fn: () => Promise<unknown>) => {
    try {
      await fn();
      await load();
    } catch (e) {
      toast.error((e as Error).message);
    }
  };

  /** Shows and seasons play their first unwatched episode. */
  const playNext = async () => {
    const episodes = await collectEpisodes(item);
    const next = episodes.find((e) => !e.watched) ?? episodes[0];
    if (next) await play(next);
    else toast.info(t("No episodes to play"));
  };

  const playable = isPlayable(item.kind);
  const container = !playable;
  const progress = progressOf(item);
  const concealed = hideSpoilers && item.kind === "episode" && !item.watched;
  const backdrop = concealed ? null : artUrl(item.backdrop);
  const markWatched = (entry: ItemSummary) => mutate(async () => {
    await backend.setWatched(entry.id, !entry.watched);
    void refreshLibraryEpisode(entry.id, entry.kind, entry.parentId);
  });
  const hue = hueOf(item.parentTitle ?? item.title);
  const file = item.files.find((f) => !f.missing) ?? item.files[0];
  const video = file?.streams.find((s) => s.kind === "video");
  const meta = [
    item.kind === "episode" && episodeCode(item),
    item.year,
    formatRuntime(item.runtimeMs, item.kind),
    item.contentRating,
    resolutionLabel(video?.height ?? item.height),
    video?.hdr,
  ].filter(Boolean);
  const music = ["artist", "album", "track"].includes(item.kind);
  const watchedLabel = container ? (music ? t("Mark all played") : t("Mark all watched")) : music ? t("Mark played") : t("Mark watched");

  return (
    <article className="animate-fade-up">
      <div className="relative -mx-10 -mt-9 mb-10 px-10 pt-9 pb-10 phone:-mx-4 phone:-mt-5 phone:mb-4 phone:px-4 phone:pt-5 phone:pb-4">
        <div
          aria-hidden
          className="absolute inset-0 -z-10"
          style={
            backdrop
              ? { backgroundImage: `linear-gradient(to bottom, transparent, var(--k-bg)), url("${backdrop}")`, backgroundSize: "cover", backgroundPosition: "center 25%", opacity: 0.35 }
              : { background: `radial-gradient(80% 120% at 0% 0%, hsl(${hue} 60% 45% / 0.28), transparent 70%)` }
          }
        />
        <Breadcrumbs item={item} />
        <div className="flex gap-8 phone:gap-5 phone:max-md:flex-col">
          <Artwork item={item} className={clsx("shrink-0 shadow-card ring-1 ring-line", item.kind === "episode" ? "w-80 phone:max-md:w-full" : "w-56 phone:w-40")} />
          <div className="flex min-w-0 flex-1 flex-col justify-end">
            {item.kind === "episode" && item.parentTitle && <div className="mb-1 text-sm font-medium text-accent">{item.parentTitle}</div>}
            <h1 className="font-display text-4xl font-semibold tracking-tight text-balance phone:text-2xl">{item.title}</h1>
            {item.originalTitle && item.originalTitle !== item.title && <div className="mt-1 text-sm text-muted">{item.originalTitle}</div>}
            <div className="mt-3 flex flex-wrap items-center gap-x-3 gap-y-1 text-sm text-muted">
              {meta.map((m, i) => (
                <span key={i} className={clsx(typeof m === "string" && /^(4K|HDR|Dolby|1080p|720p|HLG)/.test(m) && "rounded border border-line px-1.5 text-xs font-semibold text-fg")}>{m}</span>
              ))}
              {item.rating != null && (
                <span className="inline-flex items-center gap-1">
                  <Star size={13} fill="currentColor" className="text-accent" />
                  {item.rating.toFixed(1)}
                </span>
              )}
              {item.missing && <span className="inline-flex items-center gap-1 text-danger"><TriangleAlert size={13} /> {t("File missing")}</span>}
            </div>
            {item.genres.length > 0 && (
              <div className="mt-3 flex flex-wrap gap-1.5">
                {item.genres.map((g) => (
                  <Link
                    key={g}
                    to={`/${sectionOf(item.kind)}?genre=${encodeURIComponent(g)}`}
                    className="rounded-full border border-line px-2.5 py-0.5 text-xs text-muted transition-colors hover:border-accent/60 hover:text-fg"
                  >
                    {g}
                  </Link>
                ))}
              </div>
            )}
            {!concealed && item.tagline && <p className="mt-4 text-base text-fg/80 italic">{item.tagline}</p>}
            {!concealed && item.overview && <p className="mt-3 max-w-3xl text-sm leading-relaxed text-fg/85">{item.overview}</p>}
            {(item.kind === "show" || item.kind === "season") && item.childCount > 0 &&
              <p className="mt-3 text-sm text-muted">{showCount(item.unwatchedCount)}</p>}

            <div className="mt-6 flex flex-wrap items-center gap-2">
              {playable ? (
                progress != null && !item.watched ? (
                  <>
                    <Button variant="primary" icon={Play} onClick={() => void play(item, true)}>{t("Resume from {time}", { time: formatTime((item.positionMs ?? 0) / 1000) })}</Button>
                    <Button icon={RotateCcw} onClick={() => void play(item, false)}>{t("Play from start")}</Button>
                  </>
                ) : (
                  <Button variant="primary" icon={Play} disabled={item.missing} onClick={() => void play(item, false)}>{t("Play")}</Button>
                )
              ) : (item.kind === "show" || item.kind === "season") && item.childCount > 0 ? (
                <Button variant="primary" icon={Play} onClick={() => void playNext()}>{item.unwatchedCount > 0 ? t("Play next episode") : t("Play from the beginning")}</Button>
              ) : null}
              {item.kind === "show" && <FollowShow info={libraryShow(item)} />}
              <Button
                icon={item.watched ? CircleCheck : Circle}
                onClick={() => void markWatched(item)}
              >
                {item.watched ? (music ? t("Played") : t("Watched")) : watchedLabel}
              </Button>
              <IconButton
                icon={Heart}
                label={item.favorite ? t("Remove from favourites") : t("Add to favourites")}
                active={item.favorite}
                onClick={() => void mutate(() => backend.setFavorite(item.id, !item.favorite))}
              />
              {playing && item.kind !== "show" && (
                <>
                  <IconButton icon={ListStart} label={t("Play next")} onClick={() => void usePlayer.getState().enqueue([item.id], true)} />
                  <IconButton icon={ListEnd} label={t("Add to queue")} onClick={() => void usePlayer.getState().enqueue([item.id], false)} />
                </>
              )}
              {item.kind !== "artist" && <AddToListMenu itemId={item.id} itemTitle={item.title} />}
              <PluginActions itemId={item.id} />
              <IconButton icon={Pencil} label={t("Edit details")} onClick={() => setEditing(true)} />
              {ART_KINDS[item.kind] && <IconButton icon={ImagePlus} label={t("Choose artwork")} onClick={() => setPickingArt(true)} />}
              {MERGEABLE.includes(item.kind) && <IconButton icon={Combine} label={t("Merge a duplicate into this")} onClick={() => setOrganising("merge")} />}
              {item.kind === "episode" && <IconButton icon={FolderInput} label={t("Move to another show")} onClick={() => setOrganising("move")} />}
              {MATCHABLE.includes(item.kind) && (
                <>
                  <IconButton icon={Search} label={t("Fix match")} onClick={() => setFixing(true)} />
                  <IconButton
                    icon={RefreshCw}
                    label={t("Refresh metadata")}
                    disabled={refreshing}
                    onClick={async () => {
                      setRefreshing(true);
                      try {
                        const r = await backend.refreshItemMetadata(item.id);
                        if (r.type === "matched") toast.success(t("Metadata updated from {provider}", { provider: providerName(r.provider) }));
                        else if (r.type === "no_match") toast.info(t("No match found. Use Fix match to search yourself."));
                        else toast.info(t("Not looked up: {reason}", { reason: r.reason }));
                        await load();
                      } catch (e) {
                        toast.error((e as Error).message);
                      } finally {
                        setRefreshing(false);
                      }
                    }}
                  />
                </>
              )}
            </div>
            {MATCHABLE.includes(item.kind) && item.matchStatus !== "matched" && item.matchStatus !== "manual" && (
              <p className="mt-3 text-xs text-muted">
                {item.matchStatus === "failed" ? t("No online match was found for this title.") : t("Not matched with an online source yet.")}{" "}
                <button className="underline decoration-dotted hover:text-ink" onClick={() => setFixing(true)}>{t("Find a match")}</button>
              </p>
            )}
            {progress != null && !item.watched && (
              <div className="mt-4 h-1 w-72 max-w-full overflow-hidden rounded-full bg-surface-3">
                <div className="accent-gradient h-full" style={{ width: `${progress * 100}%` }} />
              </div>
            )}
          </div>
        </div>
      </div>

      {["show", "season", "artist", "album"].includes(item.kind) && children.length === 0 && (
        <EmptyState icon={FolderOpen} title={t("Nothing here yet")}>{t("Add the files to the library's folder and scan the library.")}</EmptyState>
      )}
      {item.kind === "season" && children.length > 0 && <EpisodeList episodes={children} onPlay={(e) => void play(e)} onToggle={e => void markWatched(e)} />}
      {item.kind === "album" && children.length > 0 && <TrackList tracks={children} onPlay={(track) => void play(track, false)} />}
      {item.kind === "show" && children.length > 0 && (
        <Section title={t("Seasons")}>
          <MediaGrid items={children} />
        </Section>
      )}
      {item.kind === "artist" && children.length > 0 && (
        <Section title={t("Albums")}>
          <MediaGrid items={children} />
        </Section>
      )}

      {item.credits.length > 0 && (
        <Section title={t("Cast & crew")}>
          <div className="flex flex-wrap gap-3">
            {item.credits.slice(0, 24).map((c, i) => (
              <Link key={i} to={`/person/${c.personId}`} className="flex w-48 items-center gap-2.5 rounded-xl phone:max-md:w-[calc(50%-6px)] border border-line bg-surface px-3 py-2 transition-colors hover:border-accent/50">
                <PersonAvatar name={c.name} photo={c.photoPath} size="size-9" />
                <span className="min-w-0">
                  <span className="block truncate text-sm font-medium">{c.name}</span>
                  <span className="block truncate text-xs text-muted">{c.character ?? roleLabel(c.role)}</span>
                </span>
              </Link>
            ))}
          </div>
        </Section>
      )}

      {item.files.length > 0 && (
        <Section title={item.files.length > 1 ? t("{n} versions", { n: item.files.length }) : t("File")}>
          <div className="flex flex-col gap-3">
            {item.files.map((f) => (
              <FileCard
                key={f.id}
                file={f}
                versions={item.files.length > 1}
                // Files are listed in the order playback chooses them.
                plays={f.id === item.files.find((x) => !x.missing)?.id}
                onPlay={async () => {
                  try {
                    await backend.playVersion(item.id, f.id);
                    navigate("/player");
                  } catch (e) {
                    toast.error((e as Error).message);
                  }
                }}
                onPrefer={(prefer) => void mutate(() => backend.setPreferredFile(item.id, prefer ? f.id : null))}
                onSplit={
                  item.files.length > 1 && (item.kind === "movie" || item.kind === "video")
                    ? async () => {
                        if (!window.confirm(t("Make “{name}” its own item? Use this when two different films were grouped as versions.", { name: f.path.split(/[\\/]/).pop() ?? "" }))) return;
                        try {
                          const d = await backend.splitFile(item.id, f.id);
                          toast.success(t("Split into its own item"));
                          navigate(`/item/${d.id}`);
                        } catch (e) {
                          toast.error((e as Error).message);
                        }
                      }
                    : undefined
                }
              />
            ))}
          </div>
        </Section>
      )}

      {item.externalIds.length > 0 && (
        <p className="text-xs text-faint">
          {item.externalIds.map((x) => `${x.provider}: ${x.externalId}`).join(" · ")}
        </p>
      )}

      <MatchDialog item={item} open={fixing} onClose={() => setFixing(false)} onApplied={(d) => { setItem(d); setFixing(false); void load(); toast.success(t("Match applied")); }} />
      <MergeDialog
        item={item}
        open={organising === "merge"}
        onClose={() => setOrganising(null)}
        onMerged={(d) => { setOrganising(null); setItem(d); void load(); toast.success(t("Items merged")); }}
      />
      {item.kind === "episode" && (
        <MoveEpisodeDialog
          item={item}
          open={organising === "move"}
          onClose={() => setOrganising(null)}
          onMoved={(d) => { setOrganising(null); toast.success(t("Moved to {name}", { name: d.ancestors[0]?.title ?? t("the show") })); if (d.id !== item.id) navigate(`/item/${d.id}`); else { setItem(d); void load(); } }}
        />
      )}
      {ART_KINDS[item.kind] && (
        <ArtworkDialog item={item} open={pickingArt} onClose={() => setPickingArt(false)} onChanged={(d) => setItem(d)} />
      )}
      <EditDialog item={item} open={editing} onClose={() => setEditing(false)} onSaved={(d) => { setItem(d); setEditing(false); toast.success(t("Details saved")); }} />
    </article>
  );
}

async function collectEpisodes(item: ItemSummary): Promise<ItemSummary[]> {
  if (item.kind === "season") return backend.listItems({ parentId: item.id, sort: "number", limit: 2000 });
  const seasons = await backend.listItems({ parentId: item.id, sort: "number", limit: 500 });
  const lists = await Promise.all(seasons.map((s) => backend.listItems({ parentId: s.id, sort: "number", limit: 2000 })));
  // Specials (season 0) go last.
  return lists.flat().sort((a, b) => ((a.seasonNumber || 1000) - (b.seasonNumber || 1000)) || ((a.episodeNumber ?? 0) - (b.episodeNumber ?? 0)));
}

/** The library section an item kind belongs to, for genre links. */
function sectionOf(kind: ItemSummary["kind"]): "movies" | "tv" | "music" {
  if (kind === "show" || kind === "season" || kind === "episode") return "tv";
  if (kind === "artist" || kind === "album" || kind === "track") return "music";
  return "movies";
}

function Breadcrumbs({ item }: { item: ItemDetail }) {
  const root = item.kind === "movie" || item.kind === "video" ? { to: "/movies", label: t("Movies") }
    : ["show", "season", "episode"].includes(item.kind) ? { to: "/tv", label: t("TV Shows") }
    : { to: "/music", label: t("Music") };
  return (
    <nav aria-label={t("Breadcrumbs")} className="mb-6 flex items-center gap-1.5 text-xs text-muted">
      <Link to={root.to} className="hover:text-fg">{root.label}</Link>
      {item.ancestors.map((a) => (
        <span key={a.id} className="flex items-center gap-1.5">
          <ChevronRight size={12} />
          <Link to={`/item/${a.id}`} className="hover:text-fg">{a.title}</Link>
        </span>
      ))}
    </nav>
  );
}

function EpisodeList({ episodes, onPlay, onToggle }: { episodes: ItemSummary[]; onPlay: (e: ItemSummary) => void; onToggle: (e: ItemSummary) => void }) {
  const hideSpoilers = useSettings(s => s.settings?.interface.hide_spoilers);
  return (
    <Section title={t("Episodes")}>
      <ol className="flex flex-col gap-2">
        {episodes.map((e) => {
          const progress = progressOf(e);
          return (
            <li key={e.id} className="group flex items-center gap-5 phone:gap-3 rounded-2xl border border-transparent p-2 pr-4 phone:px-0 transition-colors hover:border-line hover:bg-surface">
              <button type="button" onClick={() => onPlay(e)} aria-label={t("Play {title}", { title: e.title })} className="relative w-52 shrink-0 phone:w-32">
                <Artwork item={e} shape="wide">
                  <span className="absolute inset-0 flex items-center justify-center bg-black/40 opacity-0 transition-opacity group-hover:opacity-100 touch:opacity-100">
                    <Play size={22} fill="currentColor" className="text-white" />
                  </span>
                  {progress != null && !e.watched && (
                    <span className="absolute inset-x-2 bottom-2 h-1 overflow-hidden rounded-full bg-black/50">
                      <span className="accent-gradient block h-full" style={{ width: `${progress * 100}%` }} />
                    </span>
                  )}
                </Artwork>
              </button>
              <Link to={`/item/${e.id}`} className="min-w-0 flex-1">
                <div className="text-xs font-semibold text-muted">{episodeCode(e)}{e.runtimeMs ? ` · ${formatRuntime(e.runtimeMs)}` : ""}</div>
                <div className="mt-0.5 truncate font-medium">{e.title}</div>
                {(!hideSpoilers || e.watched) && e.overview && <p className="mt-1 line-clamp-2 text-sm text-muted">{e.overview}</p>}
              </Link>
              <IconButton
                icon={e.watched ? CircleCheck : Circle}
                label={e.watched ? t("Mark unwatched") : t("Mark watched")}
                active={e.watched}
                onClick={() => onToggle(e)}
              />
            </li>
          );
        })}
      </ol>
    </Section>
  );
}

function TrackList({ tracks, onPlay }: { tracks: ItemSummary[]; onPlay: (track: ItemSummary) => void }) {
  const multiDisc = new Set(tracks.map((tr) => tr.discNumber ?? 1)).size > 1;
  return (
    <Section title={t("Tracks")}>
      <table className="w-full text-sm">
        <tbody>
          {tracks.map((tr) => (
            <tr key={tr.id} className="group cursor-pointer border-b border-line last:border-0 hover:bg-surface" onDoubleClick={() => onPlay(tr)}>
              <td className="w-12 py-2.5 pl-3 text-muted tabular-nums">
                <span className="group-hover:hidden touch:hidden">{multiDisc ? `${tr.discNumber ?? 1}-` : ""}{tr.trackNumber ?? "–"}</span>
                <button type="button" aria-label={t("Play {title}", { title: tr.title })} onClick={() => onPlay(tr)} className="hidden text-accent group-hover:inline touch:inline touch:p-2">
                  <Play size={14} fill="currentColor" />
                </button>
              </td>
              <td className="py-2.5 font-medium">{tr.title}</td>
              <td className="py-2.5 text-muted phone:max-md:hidden">{tr.parentTitle}</td>
              <td className="py-2.5 pr-3 text-right text-muted tabular-nums">{formatRuntime(tr.runtimeMs, "track")}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </Section>
  );
}

function FileCard({
  file,
  versions,
  plays,
  onPlay,
  onPrefer,
  onSplit,
}: {
  file: FileDetail;
  /** The item has several files. */
  versions: boolean;
  /** This file is the one Play uses. */
  plays: boolean;
  onPlay: () => void;
  onPrefer: (prefer: boolean) => void;
  /** Give this file its own item (offered when there are several). */
  onSplit?: () => void;
}) {
  const describe = (s: FileDetail["streams"][number]) => {
    const parts: (string | null | undefined)[] = [s.codec?.toUpperCase(), s.profile];
    if (s.kind === "video") parts.push(s.width && s.height ? `${s.width}×${s.height}` : null, s.frameRate ? `${+s.frameRate.toFixed(3)} fps` : null, s.bitDepth ? `${s.bitDepth}-bit` : null, s.hdr);
    if (s.kind === "audio") parts.push(s.channelLayout ?? (s.channels ? `${s.channels} ch` : null), s.sampleRate ? `${s.sampleRate / 1000} kHz` : null);
    return parts.filter(Boolean).join(" · ");
  };
  return (
    <div className={clsx("rounded-2xl border bg-surface p-4", file.missing ? "border-danger/40" : "border-line")}>
      <div className="flex items-center gap-3">
        <FileVideo size={18} className="shrink-0 text-faint" />
        <div className="min-w-0 flex-1">
          <div className="truncate text-sm font-medium" title={file.path}>{file.path.split(/[\\/]/).pop()}</div>
          <div className="truncate font-mono text-[11px] text-faint" title={file.path}>{file.path.replace(/[\\/][^\\/]*$/, "") || "/"}</div>
          <div className="mt-0.5 text-xs text-muted">
            {[file.container, formatBytes(file.sizeBytes), formatBitrate(file.bitrate), file.durationMs ? formatTime(file.durationMs / 1000) : null].filter(Boolean).join(" · ")}
            {file.missing && <span className="ml-2 text-danger">{t("Missing — reconnect the drive or rescan")}</span>}
          </div>
        </div>
        {versions && plays && (
          <span className="rounded-full bg-accent-soft px-2.5 py-0.5 text-xs font-medium text-accent">{file.preferred ? t("Your choice") : t("Plays by default")}</span>
        )}
        {versions && file.preferred && <Button variant="ghost" onClick={() => onPrefer(false)}>{t("Use the best version")}</Button>}
        {versions && !plays && !file.missing && <Button variant="ghost" icon={Star} onClick={() => onPrefer(true)}>{t("Always play this")}</Button>}
        {onSplit && <IconButton icon={Split} label={t("Split into its own item")} onClick={onSplit} />}
        {!file.missing && <IconButton icon={Play} label={versions ? t("Play this version") : t("Play this file")} onClick={onPlay} />}
      </div>
      {file.streams.length > 0 && (
        <table className="mt-3 w-full text-xs">
          <tbody>
            {file.streams.map((s) => (
              <tr key={s.streamIndex} className="border-t border-line">
                <td className="w-20 py-1.5 font-medium text-muted capitalize">{STREAM_KIND[s.kind] ? t(STREAM_KIND[s.kind]!) : s.kind}</td>
                <td className="py-1.5">{describe(s)}</td>
                <td className="py-1.5 text-muted">{[s.language && languageName(s.language), s.title].filter(Boolean).join(" · ")}</td>
                <td className="py-1.5 text-right text-faint">{[s.isDefault && t("default"), s.isForced && t("forced")].filter(Boolean).join(", ")}</td>
              </tr>
            ))}
            {file.subtitles.map((s) => (
              <tr key={s.path} className="border-t border-line">
                <td className="py-1.5 font-medium text-muted">{t("External")}</td>
                <td className="py-1.5">{s.format.toUpperCase()}</td>
                <td className="py-1.5 text-muted">{s.language ? languageName(s.language) : t("Unknown language")}</td>
                <td className="py-1.5 text-right text-faint">{s.isForced ? t("forced") : ""}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}

function EditDialog({ item, open, onClose, onSaved }: { item: ItemDetail; open: boolean; onClose: () => void; onSaved: (d: ItemDetail) => void }) {
  const [form, setForm] = useState({ title: "", originalTitle: "", year: "", tagline: "", overview: "", rating: "", genres: "" });
  const [saving, setSaving] = useState(false);
  useEffect(() => {
    if (open)
      setForm({
        title: item.title,
        originalTitle: item.originalTitle ?? "",
        year: item.year ? String(item.year) : "",
        tagline: item.tagline ?? "",
        overview: item.overview ?? "",
        rating: item.rating != null ? String(item.rating) : "",
        genres: item.genres.join(", "),
      });
  }, [open, item]);

  const save = async () => {
    const edit: ItemEdit = {};
    if (form.title.trim() && form.title !== item.title) edit.title = form.title.trim();
    if (form.originalTitle !== (item.originalTitle ?? "")) edit.originalTitle = form.originalTitle;
    if (form.year !== (item.year ? String(item.year) : "")) {
      const y = Number(form.year);
      if (!Number.isInteger(y) || y < 1870 || y > 2200) return toast.error(t("Year must be a number such as 1999"));
      edit.year = y;
    }
    if (form.tagline !== (item.tagline ?? "")) edit.tagline = form.tagline;
    if (form.overview !== (item.overview ?? "")) edit.overview = form.overview;
    if (form.rating !== (item.rating != null ? String(item.rating) : "")) {
      const r = Number(form.rating);
      if (Number.isNaN(r) || r < 0 || r > 10) return toast.error(t("Rating must be between 0 and 10"));
      edit.rating = r;
    }
    const genres = form.genres.split(",").map((g) => g.trim()).filter(Boolean);
    if (genres.join(",") !== item.genres.join(",")) edit.genres = genres;
    if (!Object.keys(edit).length) return onClose();
    setSaving(true);
    try {
      onSaved(await backend.editItem(item.id, edit));
    } catch (e) {
      toast.error((e as Error).message);
    } finally {
      setSaving(false);
    }
  };

  const field = (key: keyof typeof form, label: string, props: React.InputHTMLAttributes<HTMLInputElement> = {}) => (
    <label className="mb-4 block">
      <span className="mb-1.5 flex items-center gap-1.5 text-xs font-medium text-muted">
        {label}
        {item.lockedFields.includes(key === "originalTitle" ? "original_title" : key) && <Lock size={11} aria-label={t("locked")} />}
      </span>
      <TextInput className="w-full" value={form[key]} onChange={(e) => setForm({ ...form, [key]: e.target.value })} {...props} />
    </label>
  );

  return (
    <Dialog
      open={open}
      title={t("Edit details")}
      onClose={onClose}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" disabled={saving} onClick={() => void save()}>{t("Save")}</Button>
        </>
      }
    >
      {field("title", t("Title"))}
      {field("originalTitle", t("Original title"))}
      <div className="grid grid-cols-2 gap-4">
        {field("year", t("Year"), { inputMode: "numeric" })}
        {field("rating", t("Rating (0–10)"), { inputMode: "decimal" })}
      </div>
      {field("tagline", t("Tagline"))}
      <label className="mb-4 block">
        <span className="mb-1.5 block text-xs font-medium text-muted">{t("Overview")}</span>
        <textarea
          rows={5}
          value={form.overview}
          onChange={(e) => setForm({ ...form, overview: e.target.value })}
          className="w-full rounded-lg border border-line bg-surface-2 px-3 py-2 text-sm text-fg outline-none focus:border-accent"
        />
      </label>
      {field("genres", t("Genres (comma separated)"))}
      <p className="text-xs text-muted">{t("Edited fields are locked so that metadata refreshes never overwrite them.")}</p>
    </Dialog>
  );
}

const MATCHABLE = ["movie", "show", "album", "artist"];

const PROVIDERS: Record<string, string> = { tmdb: "TMDB", tvmaze: "TVmaze", musicbrainz: "MusicBrainz" };
const providerName = (p: string) => (p.startsWith("plugin:") ? t("Plugin") : (PROVIDERS[p] ?? p));

/** Search the online source and pick the right entry for an item. */
function MatchDialog({ item, open, onClose, onApplied }: { item: ItemDetail; open: boolean; onClose: () => void; onApplied: (d: ItemDetail) => void }) {
  const [query, setQuery] = useState("");
  const [year, setYear] = useState("");
  const [results, setResults] = useState<Candidate[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const search = useCallback(async (q: string, y: string) => {
    setBusy(true);
    setError(null);
    try {
      const n = Number(y);
      setResults(await backend.searchMetadata(item.id, q, y && Number.isInteger(n) ? n : undefined));
    } catch (e) {
      setResults(null);
      setError((e as Error).message);
    } finally {
      setBusy(false);
    }
  }, [item.id]);

  useEffect(() => {
    if (!open) return;
    const y = item.year ? String(item.year) : "";
    setQuery(item.title);
    setYear(y);
    setResults(null);
    void search(item.title, y);
  }, [open, item.title, item.year, search]);

  const apply = async (c: Candidate) => {
    setBusy(true);
    try {
      onApplied(await backend.applyMatch(item.id, c.provider, c.id));
    } catch (e) {
      toast.error((e as Error).message);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open={open} title={t("Fix match")} onClose={onClose}>
      <form
        className="mb-4 flex gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          void search(query, year);
        }}
      >
        <TextInput aria-label={t("Title to search for")} className="flex-1" value={query} onChange={(e) => setQuery(e.target.value)} />
        {item.kind !== "artist" && <TextInput aria-label={t("Year")} className="w-20" inputMode="numeric" placeholder={t("Year")} value={year} onChange={(e) => setYear(e.target.value)} />}
        <Button type="submit" icon={Search} disabled={busy}>{t("Search")}</Button>
      </form>
      {error && <p className="text-sm text-danger" role="alert">{error}</p>}
      {busy && !results && <p className="text-sm text-muted">{t("Searching…")}</p>}
      {results && results.length === 0 && <p className="text-sm text-muted">{t("Nothing found. Try a shorter title or remove the year.")}</p>}
      {results && results.length > 0 && (
        <ul className="flex flex-col gap-2" aria-label={t("Search results")}>
          {results.slice(0, 12).map((c) => (
            <li key={`${c.provider}:${c.id}`}>
              <button
                disabled={busy}
                onClick={() => void apply(c)}
                className="flex w-full items-start gap-3 rounded-xl border border-line bg-surface-2 p-2 text-left transition hover:border-accent disabled:opacity-60"
              >
                <div className="h-[72px] w-12 shrink-0 overflow-hidden rounded-md bg-surface-3">
                  {c.imageUrl && <img src={c.imageUrl} alt="" loading="lazy" className="size-full object-cover" onError={(e) => (e.currentTarget.style.display = "none")} />}
                </div>
                <div className="min-w-0 flex-1">
                  <div className="truncate text-sm font-medium">
                    {c.title} {c.year && <span className="text-muted">({c.year})</span>}
                  </div>
                  {c.subtitle && <div className="truncate text-xs text-muted">{c.subtitle}</div>}
                  {c.overview && <div className="line-clamp-2 text-xs text-faint">{c.overview}</div>}
                </div>
                <span className="shrink-0 text-[10px] uppercase tracking-wide text-faint">{providerName(c.provider)}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </Dialog>
  );
}

/** Which images can be chosen for each kind of item. */
const ART_KINDS: Partial<Record<ItemSummary["kind"], PickableArt[]>> = {
  movie: ["poster", "backdrop"],
  show: ["poster", "backdrop"],
  season: ["poster"],
  album: ["cover"],
  artist: ["poster"],
};

const ART_LABEL: Record<PickableArt, string> = { poster: msg("Poster"), backdrop: msg("Background"), cover: msg("Cover") };
const ART_RESET: Record<PickableArt, string> = { poster: msg("Poster reset"), backdrop: msg("Background reset"), cover: msg("Cover reset") };
const ART_UPDATED: Record<PickableArt, string> = { poster: msg("Poster updated"), backdrop: msg("Background updated"), cover: msg("Cover updated") };
const ART_CURRENT: Record<PickableArt, string> = { poster: msg("Current poster: {source}."), backdrop: msg("Current background: {source}."), cover: msg("Current cover: {source}.") };
const ART_NONE: Record<PickableArt, string> = { poster: msg("No poster yet."), backdrop: msg("No background yet."), cover: msg("No cover yet.") };

function sourceLabel(source: string): string {
  switch (source) {
    case "user": return t("chosen by you");
    case "local": return t("from the media folder");
    case "generated": return t("generated");
    default: return t("from {provider}", { provider: providerName(source) });
  }
}

function ArtworkDialog({ item, open, onClose, onChanged }: { item: ItemDetail; open: boolean; onClose: () => void; onChanged: (d: ItemDetail) => void }) {
  const kinds = ART_KINDS[item.kind] ?? [];
  const [kind, setKind] = useState<PickableArt>(kinds[0] ?? "poster");
  const [choices, setChoices] = useState<ArtworkChoices | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  const load = useCallback(async () => {
    setError(null);
    try {
      setChoices(await backend.artworkChoices(item.id));
    } catch (e) {
      setChoices({ candidates: [], selected: [] });
      setError((e as Error).message);
    }
  }, [item.id]);

  useEffect(() => {
    if (!open) return;
    setChoices(null);
    setKind(kinds[0] ?? "poster");
    void load();
  }, [open, load]);

  const run = async (key: string, action: () => Promise<ItemDetail>, done: string) => {
    setBusy(key);
    try {
      onChanged(await action());
      toast.success(done);
      await load();
    } catch (e) {
      toast.error((e as Error).message);
    } finally {
      setBusy(null);
    }
  };

  const selected = choices?.selected.find((s) => s.kind === kind);
  const candidates = (choices?.candidates ?? []).filter((c) => c.kind === kind);
  const wide = kind === "backdrop";

  return (
    <Dialog
      open={open}
      title={t("Choose artwork")}
      onClose={onClose}
      footer={
        <>
          {selected?.source === "user" && (
            <Button icon={Undo2} disabled={busy !== null} onClick={() => void run("reset", () => backend.resetArtwork(item.id, kind), t(ART_RESET[kind]))}>
              {t("Use automatic")}
            </Button>
          )}
          <Button
            icon={FolderOpen}
            disabled={busy !== null}
            onClick={async () => {
              const path = await pickImageFile();
              if (path) await run("file", () => backend.artworkFromFile(item.id, kind, path), t(ART_UPDATED[kind]));
            }}
          >
            {t("From file…")}
          </Button>
        </>
      }
    >
      {kinds.length > 1 && (
        <div role="tablist" aria-label={t("Artwork kind")} className="mb-4 flex gap-1 rounded-lg bg-surface-2 p-1">
          {kinds.map((k) => (
            <button
              key={k}
              role="tab"
              aria-selected={k === kind}
              onClick={() => setKind(k)}
              className={clsx("flex-1 rounded-md px-3 py-1.5 text-sm transition", k === kind ? "bg-surface-3 font-medium text-fg" : "text-muted hover:text-fg")}
            >
              {t(ART_LABEL[k])}
            </button>
          ))}
        </div>
      )}
      <p className="mb-3 text-xs text-muted">
        {selected ? t(ART_CURRENT[kind], { source: sourceLabel(selected.source) }) : t(ART_NONE[kind])}{" "}
        {t("Your choice is kept when metadata is refreshed.")}
      </p>
      {error && <p className="mb-3 text-sm text-danger" role="alert">{error}</p>}
      {!choices && <p className="text-sm text-muted">{t("Loading images…")}</p>}
      {choices && candidates.length === 0 && (
        <p className="text-sm text-muted">
          {item.matchStatus === "matched" || item.matchStatus === "manual"
            ? t("The online sources have no other images for this item.")
            : t("Match this item with an online source to choose from its images, or pick an image file.")}
        </p>
      )}
      {candidates.length > 0 && (
        <ul aria-label={t("Available images")} className={clsx("grid gap-3", wide ? "grid-cols-2" : "grid-cols-3")}>
          {candidates.map((c) => (
            <CandidateTile
              key={c.url}
              c={c}
              wide={wide}
              current={selected?.remoteUrl === c.url}
              busy={busy === c.url}
              disabled={busy !== null}
              onPick={() => void run(c.url, () => backend.chooseArtwork(item.id, kind, c.url), t(ART_UPDATED[kind]))}
            />
          ))}
        </ul>
      )}
    </Dialog>
  );
}

function CandidateTile({ c, wide, current, busy, disabled, onPick }: { c: ImageCandidate; wide: boolean; current: boolean; busy: boolean; disabled: boolean; onPick: () => void }) {
  const [failed, setFailed] = useState(false);
  if (failed) return null;
  return (
    <li>
      <button
        type="button"
        disabled={disabled || current}
        onClick={onPick}
        aria-label={c.width ? t("Use this image from {provider}, {size}", { provider: providerName(c.provider), size: `${c.width}×${c.height}` }) : t("Use this image from {provider}", { provider: providerName(c.provider) })}
        className={clsx(
          "group relative block w-full overflow-hidden rounded-lg bg-surface-2 ring-2 transition disabled:cursor-default",
          wide ? "aspect-video" : "aspect-[2/3]",
          current ? "ring-accent" : "ring-transparent hover:ring-accent/60",
          busy && "animate-pulse",
        )}
      >
        <img src={c.preview} alt="" loading="lazy" onError={() => setFailed(true)} className="absolute inset-0 size-full object-cover" />
        {current && (
          <span className="absolute top-1.5 right-1.5 inline-flex items-center gap-1 rounded-full bg-accent px-1.5 py-0.5 text-[10px] font-semibold text-black">
            <Check size={10} /> {t("Current")}
          </span>
        )}
        <span className="absolute inset-x-0 bottom-0 flex justify-between bg-gradient-to-t from-black/80 to-transparent px-1.5 pt-4 pb-1 text-[10px] text-white/85">
          <span>{providerName(c.provider)}{c.language ? ` · ${c.language.toUpperCase()}` : ""}</span>
          {c.width && <span>{c.width}×{c.height}</span>}
        </span>
      </button>
    </li>
  );
}

const MERGEABLE: ItemSummary["kind"][] = ["movie", "show", "album", "artist", "video"];

/** "the movie", for "Pick the movie that…". */
const KIND_THE: Partial<Record<ItemSummary["kind"], string>> = {
  movie: msg("the movie"),
  show: msg("the show"),
  album: msg("the album"),
  artist: msg("the artist"),
  video: msg("the video"),
  episode: msg("the episode"),
};
/** "movies", for "Search movies". */
const KIND_PLURAL: Partial<Record<ItemSummary["kind"], string>> = {
  movie: msg("movies"),
  show: msg("shows"),
  album: msg("albums"),
  artist: msg("artists"),
  video: msg("videos"),
  episode: msg("episodes"),
};

const STREAM_KIND: Record<string, string> = { video: msg("Video"), audio: msg("Audio"), subtitle: msg("Subtitle"), attachment: msg("Attachment"), data: msg("Data") };

/** Search the item's library for items of one kind. */
function useItemSearch(open: boolean, libraryId: number, kind: ItemSummary["kind"], exclude: number) {
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<ItemSummary[] | null>(null);
  useEffect(() => {
    if (!open) return;
    let live = true;
    const timer = window.setTimeout(() => {
      backend
        .listItems({ libraryId, kinds: [kind], search: query.trim() || undefined, sort: "title", limit: 40 })
        .then((r) => live && setResults(r.filter((i) => i.id !== exclude)))
        .catch(() => live && setResults([]));
    }, 150);
    return () => {
      live = false;
      window.clearTimeout(timer);
    };
  }, [open, query, libraryId, kind, exclude]);
  return { query, setQuery, results };
}

function ItemChoice({ item, selected, onClick }: { item: ItemSummary; selected: boolean; onClick: () => void }) {
  return (
    <li>
      <button
        type="button"
        onClick={onClick}
        aria-pressed={selected}
        className={clsx("flex w-full items-center gap-3 rounded-xl border p-2 text-left transition", selected ? "border-accent bg-accent-soft" : "border-line bg-surface-2 hover:border-accent/60")}
      >
        <Artwork item={item} className="w-10 shrink-0" />
        <div className="min-w-0 flex-1">
          <div className="truncate text-sm font-medium">{item.title} {item.year && <span className="text-muted">({item.year})</span>}</div>
          <div className="truncate text-xs text-muted">
            {item.kind === "show" ? tn(item.childCount, "{n} season", "{n} seasons") : item.kind === "album" || item.kind === "artist" ? item.parentTitle ?? "" : formatRuntime(item.runtimeMs) ?? ""}
          </div>
        </div>
      </button>
    </li>
  );
}

function MergeDialog({ item, open, onClose, onMerged }: { item: ItemDetail; open: boolean; onClose: () => void; onMerged: (d: ItemDetail) => void }) {
  const theNoun = t(KIND_THE[item.kind] ?? msg("the item"));
  const nouns = t(KIND_PLURAL[item.kind] ?? msg("items"));
  const { query, setQuery, results } = useItemSearch(open, item.libraryId, item.kind, item.id);
  const [picked, setPicked] = useState<ItemSummary | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (open) {
      setQuery(item.title);
      setPicked(null);
    }
  }, [open, item.title, setQuery]);
  return (
    <Dialog
      open={open}
      title={t("Merge a duplicate into “{title}”", { title: item.title })}
      onClose={onClose}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>{t("Cancel")}</Button>
          <Button
            variant="primary"
            icon={Combine}
            disabled={!picked || busy}
            onClick={async () => {
              if (!picked) return;
              setBusy(true);
              try {
                onMerged(await backend.mergeItems(item.id, picked.id));
              } catch (e) {
                toast.error((e as Error).message);
              } finally {
                setBusy(false);
              }
            }}
          >
            {t("Merge")}
          </Button>
        </>
      }
    >
      <p className="mb-3 text-sm text-muted">
        {t("Pick {noun} that is really the same as this one. Its files, watch state and list entries move here, and it disappears.", { noun: theNoun })}{" "}
        {item.kind === "show" || item.kind === "album" || item.kind === "artist" ? t("Seasons, episodes, albums and tracks with the same numbers or titles are combined.") : t("Its files become versions of this one.")}
      </p>
      <TextInput aria-label={t("Search {nouns}", { nouns })} className="mb-3 w-full" value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t("Search {nouns} in this library", { nouns })} />
      {results && results.length === 0 && <p className="text-sm text-muted">{t("No other {nouns} match.", { nouns })}</p>}
      {results && results.length > 0 && (
        <ul aria-label={t("Merge candidates")} className="flex flex-col gap-2">
          {results.map((r) => <ItemChoice key={r.id} item={r} selected={picked?.id === r.id} onClick={() => setPicked(r)} />)}
        </ul>
      )}
    </Dialog>
  );
}

function MoveEpisodeDialog({ item, open, onClose, onMoved }: { item: ItemDetail; open: boolean; onClose: () => void; onMoved: (d: ItemDetail) => void }) {
  const currentShow = item.ancestors[0]?.id ?? 0;
  const { query, setQuery, results } = useItemSearch(open, item.libraryId, "show", -1);
  const [show, setShow] = useState<number>(currentShow);
  const [season, setSeason] = useState("");
  const [episode, setEpisode] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (!open) return;
    setQuery("");
    setShow(currentShow);
    setSeason(String(item.seasonNumber ?? 1));
    setEpisode(String(item.episodeNumber ?? 1));
  }, [open, currentShow, item.seasonNumber, item.episodeNumber, setQuery]);
  const s = Number(season);
  const e = Number(episode);
  const valid = show > 0 && season !== "" && episode !== "" && Number.isInteger(s) && Number.isInteger(e) && s >= 0 && e >= 0;
  return (
    <Dialog
      open={open}
      title={t("Move episode")}
      onClose={onClose}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>{t("Cancel")}</Button>
          <Button
            variant="primary"
            icon={FolderInput}
            disabled={!valid || busy}
            onClick={async () => {
              setBusy(true);
              try {
                onMoved(await backend.moveEpisode(item.id, show, s, e));
              } catch (err) {
                toast.error((err as Error).message);
              } finally {
                setBusy(false);
              }
            }}
          >
            {t("Move")}
          </Button>
        </>
      }
    >
      <p className="mb-3 text-sm text-muted">{t("Choose the show, season and episode this file really is. If that episode exists already, the two are combined. Season 0 is Specials.")}</p>
      <div className="mb-3 flex gap-2">
        <label className="flex flex-1 flex-col gap-1 text-xs text-muted">
          {t("Season")}
          <TextInput aria-label={t("Season")} inputMode="numeric" value={season} onChange={(ev) => setSeason(ev.target.value)} />
        </label>
        <label className="flex flex-1 flex-col gap-1 text-xs text-muted">
          {t("Episode")}
          <TextInput aria-label={t("Episode")} inputMode="numeric" value={episode} onChange={(ev) => setEpisode(ev.target.value)} />
        </label>
      </div>
      <TextInput aria-label={t("Search shows")} className="mb-3 w-full" value={query} onChange={(ev) => setQuery(ev.target.value)} placeholder={t("Search shows in this library")} />
      {results && (
        <ul aria-label={t("Shows")} className="flex flex-col gap-2">
          {results.map((r) => <ItemChoice key={r.id} item={r} selected={show === r.id} onClick={() => setShow(r.id)} />)}
        </ul>
      )}
    </Dialog>
  );
}
