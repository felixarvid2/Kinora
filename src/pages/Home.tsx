import { useNavigate } from "react-router";
import { Clock, FolderPlus, FolderOpen, Globe, History, Play, Sparkles } from "lucide-react";
import { Button, EmptyState, ErrorState, PageHeader, Section } from "@/components/ui";
import { backend } from "@/services/backend";
import { displayName, formatTime, relativeTime } from "@/lib/format";
import { MediaRow } from "@/components/Media";
import { useScans } from "@/stores/scans";
import { useLoad } from "@/hooks/useLoad";
import { usePlayItem } from "@/hooks/usePlayItem";
import { usePlayer } from "@/stores/player";
import { useLibraries } from "@/stores/libraries";
import { openFileDialog } from "@/hooks/usePlayerShortcuts";
import { t } from "@/i18n";

function greeting(): string {
  const h = new Date().getHours();
  return h < 5 ? t("Good night") : h < 12 ? t("Good morning") : h < 18 ? t("Good afternoon") : t("Good evening");
}

export function HomePage() {
  const revision = useScans((s) => s.revision);
  const playItem = usePlayItem();
  const location = usePlayer((p) => p.snapshot?.location);
  const libraries = useLibraries();
  const navigate = useNavigate();

  // Reload whenever playback starts or stops.
  const inProgress = useLoad(() => backend.continueWatching(12), [location, revision]);
  const played = useLoad(() => backend.playbackHistory(12), [location, revision]);
  const home = useLoad(() => backend.homeRows(), [location, revision]);
  const rows = home.data;
  const history = played.data;
  // One message, however many of them failed; the rest of the page stays.
  const error = home.error ?? inProgress.error ?? played.error ?? (libraries.loaded ? null : libraries.error);
  const retry = () => Promise.all([home.reload(), inProgress.reload(), played.reload(), ...(libraries.loaded ? [] : [libraries.refresh()])]);

  // Library files show up in the library rows; this row is for loose files and streams.
  const looseResume = (inProgress.data ?? []).filter((p) => p.fileId == null);
  const hasLibraryResume = !!rows?.continueWatching.length;

  const open = async (loc: string, resumeIt = true) => {
    if (await usePlayer.getState().open(loc, resumeIt)) navigate("/player");
  };

  return (
    <>
      <PageHeader
        title={greeting()}
        pageName={t("Home")}
        subtitle={t("Play anything, straight from disk or the network.")}
        actions={
          <>
            <Button icon={Globe} onClick={() => navigate("/network")}>{t("Open URL")}</Button>
            <Button icon={FolderOpen} variant="primary" onClick={() => void openFileDialog().then(() => navigate("/player"))}>
              {t("Open file")}
            </Button>
          </>
        }
      />

      {error && <ErrorState error={error} onRetry={retry} />}

      {hasLibraryResume && (
        <Section title={t("Continue watching")}>
          <MediaRow items={rows!.continueWatching} shape="wide" onPlay={(i) => void playItem(i)} />
        </Section>
      )}
      {!!rows?.nextUp.length && (
        <Section title={t("Next up")}>
          <MediaRow items={rows.nextUp} shape="wide" onPlay={(i) => void playItem(i)} />
        </Section>
      )}

      {(looseResume.length > 0 || (inProgress.data && rows && !hasLibraryResume)) && (
      <Section title={hasLibraryResume ? t("Other files in progress") : t("Continue watching")}>
        {looseResume.length ? (
          <div className="grid grid-cols-[repeat(auto-fill,minmax(260px,1fr))] gap-4">
            {looseResume.map((p) => {
              const pct = p.durationMs ? Math.min(100, (p.positionMs / p.durationMs) * 100) : 0;
              return (
                <button
                  key={p.location}
                  type="button"
                  onClick={() => void open(p.location)}
                  className="group relative flex h-36 flex-col justify-end overflow-hidden rounded-2xl border border-line bg-gradient-to-br from-surface-2 to-surface p-4 text-left transition-transform duration-200 hover:-translate-y-0.5 hover:border-accent/40"
                >
                  <div className="absolute top-4 right-4 flex size-10 items-center justify-center rounded-full bg-surface-3 text-fg opacity-0 transition-opacity group-hover:opacity-100 touch:opacity-100">
                    <Play size={16} fill="currentColor" className="ml-0.5" />
                  </div>
                  <div className="truncate font-semibold">{displayName(p.location)}</div>
                  <div className="mt-1 text-xs text-muted">
                    {p.durationMs
                      ? t("{position} of {duration}", { position: formatTime(p.positionMs / 1000), duration: formatTime(p.durationMs / 1000) })
                      : formatTime(p.positionMs / 1000)}{" "}
                    · {relativeTime(p.updatedAt)}
                  </div>
                  <div className="mt-3 h-1 overflow-hidden rounded-full bg-surface-3">
                    <div className="accent-gradient h-full" style={{ width: `${pct}%` }} />
                  </div>
                </button>
              );
            })}
          </div>
        ) : (
          <EmptyState icon={Clock} title={t("Nothing in progress")}>
            {t("Files you stop part-way through appear here, and resume where you left off.")}
          </EmptyState>
        )}
      </Section>
      )}

      {!!rows?.recentlyAddedMovies.length && (
        <Section title={t("Recently added movies")} action={<Button variant="ghost" onClick={() => navigate("/movies")}>{t("See all")}</Button>}>
          <MediaRow items={rows.recentlyAddedMovies} onPlay={(i) => void playItem(i)} />
        </Section>
      )}
      {!!rows?.recentlyAddedShows.length && (
        <Section title={t("Recently added shows")} action={<Button variant="ghost" onClick={() => navigate("/tv")}>{t("See all")}</Button>}>
          <MediaRow items={rows.recentlyAddedShows} />
        </Section>
      )}
      {!!rows?.favorites.length && (
        <Section title={t("Favourites")}>
          <MediaRow items={rows.favorites} />
        </Section>
      )}

      {libraries.loaded && !libraries.libraries.length && (
        <Section title={t("Your library")}>
          <EmptyState
            icon={Sparkles}
            title={t("Build your library")}
            action={<Button icon={FolderPlus} variant="primary" onClick={() => navigate("/settings/libraries")}>{t("Add a library")}</Button>}
          >
            {t("Point Kinora at your movie, TV and music folders. Everything stays on your machine.")}
          </EmptyState>
        </Section>
      )}

      {history && <Section title={t("Recently played")}>
        {history.length ? (
          <ul className="divide-y divide-line overflow-hidden rounded-2xl border border-line bg-surface">
            {history.map((h) => (
              <li key={h.id}>
                <button
                  type="button"
                  onClick={() => void open(h.location)}
                  className="flex w-full items-center gap-4 px-5 py-3 text-left transition-colors hover:bg-surface-2"
                >
                  <History size={16} className="shrink-0 text-faint" />
                  <span className="min-w-0 flex-1">
                    <span className="block truncate text-sm font-medium">{h.title || displayName(h.location)}</span>
                    <span className="block truncate text-xs text-faint">{h.location}</span>
                  </span>
                  <span className="shrink-0 text-xs text-muted">
                    {h.completed ? t("Finished") : h.positionMs ? t("Stopped at {time}", { time: formatTime(h.positionMs / 1000) }) : t("Played")} · {relativeTime(h.startedAt)}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        ) : (
          <EmptyState icon={History} title={t("No playback history yet")}>{t("Open a file to get started.")}</EmptyState>
        )}
      </Section>}
    </>
  );
}
