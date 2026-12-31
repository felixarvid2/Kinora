import { useState } from "react";
import { useNavigate } from "react-router";
import { Info, LoaderCircle, Play } from "lucide-react";
import clsx from "clsx";
import { t } from "@/i18n";
import { previewOnFocus } from "@/lib/tvPreview";
import { useLoad } from "@/hooks/useLoad";
import { useOpenHistory } from "@/hooks/useOpenHistory";
import { usePlayItem } from "@/hooks/usePlayItem";
import { usePlayStreamTitle } from "@/hooks/usePlayStreamTitle";
import { formatTime } from "@/lib/format";
import { episodeCode, hueOf, isPlayable, subtitleOf } from "@/lib/items";
import { artUrl, backend } from "@/services/backend";
import { cardId, linkForMedia, type HomeCard } from "@/services/homeContent";
import { episodeCode as streamCode } from "@/services/openStreams";
import { resumeTitle, streamCard, validImage } from "@/services/resumeArtwork";
import { parseStreamLocation, parseStreamTitle } from "@/services/streamResume";
import { useSettings } from "@/stores/settings";
import { toast } from "@/stores/toasts";
import type { LibraryStream } from "@/services/streamLibrary";
import { PosterCard } from "./Media";
import { ResumeCard } from "./ResumeCard";
import { StreamPoster } from "./StreamPoster";
import { Button } from "./ui";

type Media = Extract<HomeCard, { kind: "media" }>;

function usePlayMedia() {
  const local = usePlayItem();
  const navigate = useNavigate();
  return async ({ item, server }: Media) => {
    try {
      if (!server) return await local(item);
      if (!isPlayable(item.kind)) return navigate(linkForMedia(item, server));
      await backend.playRemote(server.id, [item.id], 0, [item.title]);
      navigate("/player");
    } catch (e) {
      toast.error((e as Error).message);
    }
  };
}

function streamSubtitle(item: LibraryStream) {
  if (item.episode) return streamCode(item.episode.season, item.episode.episode);
  return [item.year, parseStreamTitle(item.location)?.type === "series" ? t("TV series") : t("Film")].filter(Boolean).join(" · ");
}

export function Featured({ card, images }: { card: HomeCard; images: boolean }) {
  const navigate = useNavigate();
  const media = card.kind === "media" ? card : null;
  const item = media?.item;
  const stream = card.kind === "media" ? undefined : card.stream;
  const history = card.kind === "history" ? card : null;
  const playMedia = usePlayMedia();
  const playStream = usePlayStreamTitle(stream);
  const open = useOpenHistory();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState<string[]>([]);
  const [wideCover, setWideCover] = useState<string>();
  const saved = useLoad(async () => history ? streamCard(history.position.location) : null, [history?.position.location]);
  const title = item ? (item.kind === "episode" ? item.parentTitle || item.title : item.title)
    : stream?.title || saved.data?.title || history?.title || resumeTitle(history?.position.location ?? "");
  const subtitle = item ? (item.kind === "episode" ? [episodeCode(item), item.title].filter(Boolean).join(" · ") : subtitleOf(item))
    : stream && streamSubtitle(stream);
  const position = item?.positionMs ?? history?.position.positionMs ?? stream?.resume?.positionMs;
  const duration = item?.runtimeMs ?? history?.position.durationMs ?? stream?.resume?.durationMs;
  const hide = useSettings(s => s.settings?.interface.hide_spoilers);
  const concealed = hide && item?.kind === "episode" && !item.watched;
  const hideStill = hide && history && parseStreamLocation(history.position.location)?.episode;
  const overview = !concealed && (item?.overview || (card.kind === "stream" && card.overview));
  const landscape = item ? !concealed && !media?.server && artUrl(item.backdrop)
    : images && !hideStill && ((card.kind === "stream" && card.backdrop) || saved.data?.images[0]);
  const cover = item ? !concealed && artUrl(item.poster) : images && stream?.poster;
  const picture = [landscape, cover].find((url): url is string => !!url && !failed.includes(url) && (!!item || validImage(url)));
  const hue = hueOf(title);
  const details = () => {
    if (media) navigate(linkForMedia(media.item, media.server));
    else if (stream) navigate("/streams", { state: { streamTitle: stream } });
  };
  const play = async () => {
    setBusy(true);
    try {
      if (media) await playMedia(media);
      else if (history) await open(history.position.location, history.title, history.position.positionMs);
      else await playStream.play();
    } finally { setBusy(false); }
  };
  return (
    <section aria-label={t("Featured")} className="relative isolate mb-9 flex min-h-72 items-end overflow-hidden rounded-3xl border border-line bg-surface shadow-card lg:min-h-88 phone:mb-6 phone:min-h-64 phone:rounded-2xl">
      <div aria-hidden className="absolute inset-0 -z-30" style={{ background: "radial-gradient(ellipse at 85% 20%, hsl(" + hue + " 42% 42%), hsl(" + hue + " 32% 14%) 66%)" }} />
      {picture && <img alt="" src={picture} referrerPolicy="no-referrer" decoding="async" fetchPriority="high"
        className={clsx("absolute inset-y-0 right-0 -z-20 h-full object-cover object-[center_30%]",
          picture === landscape || picture === wideCover ? "w-full" : "w-[44%] phone:w-[66%]")}
        onLoad={({ currentTarget: img }) => { if (img.naturalWidth > img.naturalHeight * 1.2) setWideCover(picture); }}
        onError={() => setFailed(old => [...old, picture])} />}
      <div aria-hidden className="absolute inset-0 -z-10 bg-linear-to-r from-black/90 via-black/60 to-black/5 phone:via-black/45" />
      <div aria-hidden className="absolute inset-0 -z-10 bg-linear-to-t from-black/75 to-transparent" />
      <div className="w-full max-w-2xl p-8 text-white phone:p-5">
        <p className="mb-2 truncate text-xs font-semibold tracking-wider text-white/85">
          {media ? media.server?.name ?? t("Your library") : t("Streams")}
          {subtitle && "  ·  " + subtitle}
        </p>
        <h2 className="font-display line-clamp-2 text-4xl leading-tight font-semibold tracking-tight phone:text-2xl">{title}</h2>
        {overview && <p className="mt-3 line-clamp-2 max-w-lg text-sm leading-relaxed text-white/85">{overview}</p>}
        {!!position && !!duration && <div className="mt-4 h-1 max-w-xs overflow-hidden rounded-full bg-white/25">
          <div className="accent-gradient h-full" style={{ width: Math.min(100, 100 * position / duration) + "%" }} />
        </div>}
        <div className="mt-5 flex flex-wrap gap-2">
          <Button variant="primary" icon={busy ? LoaderCircle : Play} disabled={busy} className="h-11" onClick={() => void play()}>
            {position ? t("Resume at {time}", { time: formatTime(position / 1000) }) : t("Play now")}
          </Button>
          {(media || stream) && <Button variant="ghost" icon={Info} className="h-11 bg-white/15 text-white hover:bg-white/25" onClick={details}>
            {t("Details")}
          </Button>}
        </div>
      </div>
    </section>
  );
}

function StreamTile({ card, images, wide }: { card: Extract<HomeCard, { kind: "stream" }>; images: boolean; wide: boolean }) {
  const { stream } = card;
  const navigate = useNavigate();
  const { busy, play } = usePlayStreamTitle(stream);
  const src = wide && card.backdrop || stream.poster;
  return <div className="relative min-w-0">
    <button data-tv-card="" data-tv-link={stream.title + stream.year}
      onFocus={event => previewOnFocus(event, { title: stream.title, detail: streamSubtitle(stream),
        artwork: images && validImage(src) ? src : null })}
      className="group w-full rounded-xl text-left" aria-label={t("Open {title}", { title: stream.title })}
      onClick={() => navigate("/streams", { state: { streamTitle: stream } })}>
      <StreamPoster captioned title={stream.title} src={images && validImage(src) ? src : undefined}
        className={clsx("shadow-card ring-1 ring-line group-hover:ring-accent", wide && "aspect-video!")} />
      <span className="mt-2.5 block truncate text-sm font-medium">{stream.title}</span>
      <span className="block truncate text-xs text-muted">{streamSubtitle(stream)}</span>
    </button>
    <button onClick={() => void play()} disabled={busy} aria-label={t("Play {title}", { title: stream.title })}
      className="absolute top-2 right-2 grid size-10 place-items-center rounded-full bg-black/70 text-white ring-1 ring-white/25 hover:bg-accent">
      {busy ? <LoaderCircle size={16} className="animate-spin" /> : <Play size={16} fill="currentColor" />}
    </button>
  </div>;
}

export function HomeShelf({ cards, images, wide = false }: { cards: HomeCard[]; images: boolean; wide?: boolean }) {
  const play = usePlayMedia();
  const open = useOpenHistory();
  const [opening, setOpening] = useState<string | null>(null);
  return <div data-tv-row={wide ? "wide" : "poster"} className={clsx("flex snap-x snap-proximity gap-4 overflow-x-auto py-2 px-1 [&>*]:shrink-0 [&>*]:snap-start",
    wide ? "[&>*]:w-[min(90%,19rem)]" : "[&>*]:w-40 phone:[&>*]:w-32")}>
    {cards.map(card => {
      const key = cardId(card);
      if (card.kind === "media") return <PosterCard key={key} item={card.item} shape={wide ? "wide" : "poster"}
        linkFor={card.server ? item => linkForMedia(item, card.server) : undefined}
        onPlay={isPlayable(card.item.kind) && !card.item.missing ? () => void play(card) : undefined} />;
      if (card.kind === "stream") return <StreamTile key={key} card={card} images={images} wide={wide} />;
      const p = card.position;
      return <ResumeCard key={key} position={p} busy={opening === key} onPlay={choose => {
        setOpening(key);
        void open(p.location, card.title, p.positionMs, choose).finally(() => setOpening(v => v === key ? null : v));
      }} />;
    })}
  </div>;
}
