import { Fragment, useMemo, useSyncExternalStore, type ReactNode } from "react";
import { useOnline } from "@/hooks/useOnline";
import { useHomeServers } from "@/hooks/useHomeServers";
import { useFollowedCards } from "@/hooks/useFollowedCards";
import { CalendarButton } from "@/components/FollowShow";
import { homeLabels, homeLayout, type HomeSection } from "@/services/homeLayout";
import { cardId, combineCards, mediaCards, recommendations, resumableStreams, trendingCards, type HomeCard } from "@/services/homeContent";
import { observeSuggestions, suggestionsRevision, streamSuggestions } from "@/services/localSuggestions";
import { libraryStreams } from "@/services/streamLibrary";
import { useProfileRevision } from "@/services/profileQueue";
import { Featured, HomeShelf } from "@/components/HomeShelf";
import { useNavigate } from "react-router";
import { Clock, FolderPlus, FolderOpen, Globe, History, Sparkles } from "lucide-react";
import { Button, EmptyState, ErrorState, PageHeader, Section } from "@/components/ui";
import { useOpenHistory } from "@/hooks/useOpenHistory";
import { parseStreamLocation } from "@/services/streamResume";
import { backend } from "@/services/backend";
import { displayName, formatTime, relativeTime } from "@/lib/format";
import { ProfileQueue } from "@/components/ProfileQueue";
import { SavedStreams } from "@/components/SavedStreams";
import { useScans } from "@/stores/scans";
import { useLoad } from "@/hooks/useLoad";
import { useNextLocal } from "@/hooks/useNextLocal";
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
  const layout = useSettings(s => s.settings?.interface);
  const settingsError = useSettings(s => s.error);
  const { order, visible } = useMemo(() => homeLayout(layout ?? { home_sections: [] }), [layout]);
  const profile = useProfileRevision(s => s.value);
  const online = useOnline();
  const images = !!useSettings(s => s.settings?.metadata.online_lookup) && online;
  const revision = useScans((s) => s.revision);
  const open = useOpenHistory();
  const location = usePlayer((p) => p.snapshot?.location);
  const libraries = useLibraries();
  const navigate = useNavigate();

  // Reload whenever playback starts or stops.
  const inProgress = useLoad(() => backend.continueWatching(12), [location, revision, profile]);
  const played = useLoad(() => backend.playbackHistory(12), [location, revision, profile]);
  const saved = useLoad(() => backend.savedStreams(), []);
  const home = useLoad(() => backend.homeRows(), [location, revision, profile]);
  const rows = home.data;
  const history = played.data;
  const remote = useHomeServers(visible, online, profile, location);
  const following = useFollowedCards(visible.has("following"), online);
  const streams = useLoad(async () => {
    const [pinned, activity] = await Promise.all([backend.streamTitles(), backend.streamActivity()]);
    const library = await libraryStreams(pinned, activity, usePlayer.getState().snapshot);
    return { library, activity, pinned };
  }, [location, profile]);
  const trending = useLoad(async () => images && visible.has("trending") ? trendingCards() : [], [images, visible]);
  const related = useLoad(async () => rows && visible.has("recommendations") ? recommendations(rows) : [], [rows, visible]);

  const publicTitles = useSyncExternalStore(observeSuggestions, suggestionsRevision);
  const similar = useLoad(async ():Promise<HomeCard[]> => {
    if (!online || !visible.has("recommendations") || !streams.data) return [];
    const matches=streamSuggestions(streams.data.activity,streams.data.pinned,history??[]);
    if (!matches.length) return [];
    const providers=await backend.streamPlugins().catch(()=>[]);
    return providers.some(p=>p.id==="org.kinora.open-streams") ? matches.map(stream=>({kind:"stream",stream})) : [];
  }, [online, visible, streams.data, publicTitles, history]);

  // One message, however many of them failed; the rest of the page stays.
  const error = settingsError ?? saved.error ?? home.error ?? inProgress.error ?? played.error ?? streams.error ?? (libraries.loaded ? null : libraries.error);
  const retry = () => Promise.all([saved.reload(), streams.reload(), home.reload(), inProgress.reload(), played.reload(),
    ...(!libraries.loaded ? [libraries.refresh()] : []), ...(settingsError ? [useSettings.getState().load()] : [])]);

  const library = streams.data?.library ?? [];
  const titles = new Map((history ?? []).map(h => [h.location, h.title]));
  const resume = combineCards(
    mediaCards(rows?.continueWatching ?? []), resumableStreams(inProgress.data ?? [], library, titles), remote.cards("continue"),
  );
  const next = combineCards(mediaCards(rows?.nextUp ?? []), library
    .filter(item => item.episode && !item.resume && (item.completed ?? 0) > 0)
    .map(stream => ({ kind: "stream", stream })), remote.cards("next"));
  const recent = remote.cards("recent");
  const added = (kind: "movie" | "show") => combineCards(
    mediaCards((kind === "movie" ? rows?.recentlyAddedMovies : rows?.recentlyAddedShows) ?? []),
    recent.filter(c => c.kind === "media" && c.item.kind === kind),
  ).sort((a, b) => a.kind === "media" && b.kind === "media" ? b.item.addedAt - a.item.addedAt : 0).slice(0, 24);
  const favorites = combineCards(mediaCards(rows?.favorites ?? []), remote.cards("favorites"));
  const pinned: HomeCard[] = library.filter(item => !item.automatic).map(stream => ({ kind: "stream", stream }));
  const shelves: Partial<Record<HomeSection, HomeCard[]>> = {
    continue_watching: resume,
    next_up: next,
    following,
    recently_added_movies: added("movie"),
    recently_added_shows: added("show"),
    favorites,
    my_list: combineCards(pinned, visible.has("favorites") ? [] : favorites),
    trending: images ? combineCards(trending.data ?? []) : [],
    recommendations: combineCards(mediaCards(related.data ?? []).slice(0,6),online ? similar.data ?? [] : [],
      mediaCards(related.data ?? []).slice(6)).slice(0,20),
  };
  // Hidden rows must not reappear in the feature, even briefly during start-up.
  const candidates: HomeSection[] = ["continue_watching", "next_up", "following", "my_list", "recently_added_movies", "recommendations", "trending", "favorites"];
  const selection = candidates.flatMap(key => visible.has(key) ? shelves[key] ?? [] : []).find(card => {
    if (card.kind === "media") return !card.item.missing && ["episode", "movie", "video"].includes(card.item.kind);
    return card.kind === "stream" || !!parseStreamLocation(card.position.location);
  });
  const show = !selection && visible.has("featured") && visible.has("recently_added_shows")
    ? rows?.recentlyAddedShows.find(item => !item.missing && item.unwatchedCount !== 0) : undefined;
  const episode = useNextLocal(show);
  const featured: HomeCard | undefined = selection ?? (show && episode ? { kind: "media", item: {
    ...episode, parentTitle: show.title, backdrop: show.backdrop ?? episode.backdrop, poster: show.poster ?? episode.poster,
  } } : undefined);
  const hasSelection = visible.has("featured") && !!featured;

  function section(key: HomeSection): ReactNode {
    if (key === "featured") return featured && <Featured key={cardId(featured)} card={featured} images={images} />;
    if (key === "profile_queue") return <ProfileQueue revision={revision} showNext={false} />;
    if (key === "recently_added") return <SavedStreams items={saved.data ?? []} reload={saved.reload} row />;
    if (key === "recently_watched") return history && (!hasSelection || history.length > 0) && <Section title={t("Recently played")}>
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
      </Section>;
    const cards = shelves[key];
    if (!cards?.length) {
      if (key !== "continue_watching" || !inProgress.data || !rows) return null;
      if (hasSelection) return <p className="mb-6 flex items-center gap-2 text-sm text-muted">
        <Clock size={16} aria-hidden />{t("Nothing in progress")}
      </p>;
      return <Section title={t("Continue watching")}>
        <EmptyState icon={Clock} title={t("Nothing in progress")}>
          {t("Files you stop part-way through appear here, and resume where you left off.")}
        </EmptyState>
      </Section>;
    }
    const all = key === "recently_added_movies" ? "/movies" : key === "recently_added_shows" ? "/tv" : null;
    return <Section title={t(homeLabels[key])} action={all && <Button variant="ghost" onClick={() => navigate(all)}>{t("See all")}</Button>}>
      {key === "recommendations" && <p className="mb-2 text-sm text-muted">{t("Based on this profile’s history and favourites. Matches are calculated on this device.")}</p>}
      <HomeShelf cards={cards} images={images} wide={key === "continue_watching" || key === "next_up" || key === "following"} />
    </Section>;
  }

  return (
    <>
      <PageHeader
        title={greeting()}
        pageName={t("Home")}
        subtitle={t("Play anything, straight from disk or the network.")}
        actions={
          <>
            <Button onClick={() => navigate("/discover")}>{t("Find something to watch")}</Button>
            <CalendarButton compact />
            <Button icon={Globe} onClick={() => navigate("/network")}>{t("Open URL")}</Button>
            <Button icon={FolderOpen} variant="primary" onClick={() => void openFileDialog().then(() => navigate("/player"))}>
              {t("Open file")}
            </Button>
          </>
        }
      />

      {error && <ErrorState error={error} onRetry={retry} />}

      {order.map(key => visible.has(key) && <Fragment key={key}>{section(key)}</Fragment>)}
      {remote.unavailable && <div role="status" className="mb-6 flex items-center gap-3 text-sm text-muted">
        {t("Some server titles are unavailable.")}
        <Button onClick={remote.reload}>{t("Try again")}</Button>
      </div>}

      {libraries.loaded && !libraries.libraries.length && !saved.data?.length && !library.length && !recent.length && !following.length && (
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
    </>
  );
}
