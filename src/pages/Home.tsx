import { useState } from "react";
import { useNavigate } from "react-router";
import { Clock, FolderPlus, FolderOpen, Globe, History, Sparkles } from "lucide-react";
import { Button, EmptyState, ErrorState, PageHeader, Section } from "@/components/ui";
import { useOpenHistory } from "@/hooks/useOpenHistory";
import { parseStreamLocation } from "@/services/streamResume";
import { backend } from "@/services/backend";
import { displayName, formatTime, relativeTime } from "@/lib/format";
import { ProfileQueue } from "@/components/ProfileQueue";
import { SavedStreams } from "@/components/SavedStreams";
import { ResumeCard } from "@/components/ResumeCard";
import { MediaRow } from "@/components/Media";
import { useScans } from "@/stores/scans";
import { useLoad } from "@/hooks/useLoad";
import { usePlayItem } from "@/hooks/usePlayItem";
import { usePlayer } from "@/stores/player";
import { useSettings } from "@/stores/settings";
import { useLibraries } from "@/stores/libraries";
import { openFileDialog } from "@/hooks/usePlayerShortcuts";
import { t } from "@/i18n";

function greeting(): string {
  const h = new Date().getHours();
  return h < 5 ? t("Good night") : h < 12 ? t("Good morning") : h < 18 ? t("Good afternoon") : t("Good evening");
}

export function HomePage() {
  const sections = useSettings((s) => s.settings?.interface.home_sections);
  const show = (key: string) => !sections || sections.includes(key);
  const revision = useScans((s) => s.revision);
  const playItem = usePlayItem();
  const location = usePlayer((p) => p.snapshot?.location);
  const libraries = useLibraries();
  const navigate = useNavigate();

  // Reload whenever playback starts or stops.
  const inProgress = useLoad(() => backend.continueWatching(12), [location, revision]);
  const played = useLoad(() => backend.playbackHistory(12), [location, revision]);
  const saved = useLoad(() => backend.savedStreams(), []);
  const home = useLoad(() => backend.homeRows(), [location, revision]);
  const rows = home.data;
  const history = played.data;
  // One message, however many of them failed; the rest of the page stays.
  const error = saved.error ?? home.error ?? inProgress.error ?? played.error ?? (libraries.loaded ? null : libraries.error);
  const retry = () => Promise.all([saved.reload(), home.reload(), inProgress.reload(), played.reload(), ...(libraries.loaded ? [] : [libraries.refresh()])]);

  // Library files show up in the library rows; this row is for loose files and streams.
  const looseResume = (inProgress.data ?? []).filter((p) => p.fileId == null);
  const hasLibraryResume = show("continue_watching") && !!rows?.continueWatching.length;

  const open = useOpenHistory();
  const [opening, setOpening] = useState<string | null>(null);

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

      {show("continue_watching") && <ProfileQueue revision={revision} />}
      {hasLibraryResume && (
        <Section title={t("Continue watching")}>
          <MediaRow items={rows!.continueWatching} shape="wide" onPlay={(i) => void playItem(i)} />
        </Section>
      )}
      {show("continue_watching") && !!rows?.nextUp.length && (
        <Section title={t("Next up")}>
          <MediaRow items={rows.nextUp} shape="wide" onPlay={(i) => void playItem(i)} />
        </Section>
      )}

      {show("continue_watching") && (looseResume.length > 0 || (inProgress.data && rows && !hasLibraryResume)) && (
      <Section title={hasLibraryResume ? t("Other files in progress") : t("Continue watching")}>
        {looseResume.length ? (
          <div className="flex snap-x snap-proximity gap-4 overflow-x-auto py-2 [&>*]:w-[min(90%,22rem)] [&>*]:shrink-0 [&>*]:snap-start [&>*:only-child]:w-full">
            {looseResume.map((p) => (
              <ResumeCard key={p.location} position={p} busy={opening === p.location}
                onPlay={(choose) => {
                  const title = history?.find((h) => h.location === p.location)?.title;
                  setOpening(p.location);
                  void open(p.location, title, p.positionMs, choose).finally(() => setOpening((v) => v === p.location ? null : v));
                }} />
            ))}
          </div>
        ) : (
          <EmptyState icon={Clock} title={t("Nothing in progress")}>
            {t("Files you stop part-way through appear here, and resume where you left off.")}
          </EmptyState>
        )}
      </Section>
      )}

      {show("recently_added") && <SavedStreams items={saved.data ?? []} reload={saved.reload} row />}
      {show("recently_added_movies") && !!rows?.recentlyAddedMovies.length && (
        <Section title={t("Recently added movies")} action={<Button variant="ghost" onClick={() => navigate("/movies")}>{t("See all")}</Button>}>
          <MediaRow items={rows.recentlyAddedMovies} onPlay={(i) => void playItem(i)} />
        </Section>
      )}
      {show("recently_added_shows") && !!rows?.recentlyAddedShows.length && (
        <Section title={t("Recently added shows")} action={<Button variant="ghost" onClick={() => navigate("/tv")}>{t("See all")}</Button>}>
          <MediaRow items={rows.recentlyAddedShows} />
        </Section>
      )}
      {show("favorites") && !!rows?.favorites.length && (
        <Section title={t("Favourites")}>
          <MediaRow items={rows.favorites} />
        </Section>
      )}

      {libraries.loaded && !libraries.libraries.length && !saved.data?.length && (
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

      {show("recently_watched") && history && <Section title={t("Recently played")}>
        {history.length ? (
          <ul className="divide-y divide-line overflow-hidden rounded-2xl border border-line bg-surface">
            {history.map((h) => (
              <li key={h.id}>
                <button
                  type="button"
                  onClick={() => void open(h.location, h.title)}
                  className="flex w-full items-center gap-4 px-5 py-3 text-left transition-colors hover:bg-surface-2"
                >
                  <History size={16} className="shrink-0 text-faint" />
                  <span className="min-w-0 flex-1">
                    <span className="block truncate text-sm font-medium">{h.title || displayName(h.location)}</span>
                    <span className="block truncate text-xs text-faint">{parseStreamLocation(h.location) ? t("Streams") : h.location}</span>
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
