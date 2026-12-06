// Artwork, cards, rows and grids for library items.

import clsx from "clsx";
import { useState, type ReactNode } from "react";
import { Link } from "react-router";
import { Check, Disc3, Heart, Mic2, Play, TriangleAlert } from "lucide-react";
import type { ItemSummary } from "@/types/api";
import { artUrl } from "@/services/backend";
import { artShape, hueOf, progressOf, subtitleOf, type ArtShape } from "@/lib/items";
import { t } from "@/i18n";

const ASPECT: Record<ArtShape, string> = { poster: "aspect-[2/3]", square: "aspect-square", wide: "aspect-video" };

/** Artwork, or a generated title card when there is none (or it fails to load). */
export function Artwork({ item, shape, className, children }: { item: ItemSummary; shape?: ArtShape; className?: string; children?: ReactNode }) {
  const s = shape ?? artShape(item.kind);
  const src = artUrl(item.poster);
  const [failed, setFailed] = useState(false);
  // Episodes, seasons and tracks share their show's or artist's colour.
  const hue = hueOf(item.parentTitle && ["season", "episode", "track"].includes(item.kind) ? item.parentTitle : item.title);
  return (
    <div className={clsx("relative overflow-hidden rounded-xl bg-surface-2", ASPECT[s], className)}>
      {src && !failed ? (
        <img src={src} alt="" loading="lazy" decoding="async" onError={() => setFailed(true)} className="absolute inset-0 size-full object-cover" />
      ) : (
        <div
          aria-hidden
          className="absolute inset-0 flex flex-col justify-end p-3"
          style={{
            background: `radial-gradient(120% 90% at 15% 0%, hsl(${hue} 70% 58% / 0.55), transparent 60%), linear-gradient(160deg, hsl(${hue} 35% 22%), hsl(${(hue + 40) % 360} 30% 11%))`,
          }}
        >
          {item.kind === "artist" ? (
            <Mic2 className="absolute top-1/2 left-1/2 -translate-1/2 text-white/25" size={44} />
          ) : item.kind === "album" || item.kind === "track" ? (
            <Disc3 className="absolute top-1/2 left-1/2 -translate-1/2 text-white/25" size={44} />
          ) : null}
          <span className={clsx("font-display leading-tight font-semibold text-white/90 drop-shadow", s === "wide" ? "line-clamp-2 text-sm" : "line-clamp-3 text-base")}>
            {item.kind === "season" ? item.parentTitle : item.title}
          </span>
          {item.kind === "season" && <span className="text-xs text-white/70">{item.title}</span>}
        </div>
      )}
      {children}
    </div>
  );
}

function Badges({ item }: { item: ItemSummary }) {
  const progress = progressOf(item);
  const isContainer = item.kind === "show" || item.kind === "season";
  return (
    <>
      {item.missing && (
        <span title={t("File missing")} className="absolute top-2 left-2 flex size-6 items-center justify-center rounded-full bg-danger text-white">
          <TriangleAlert size={13} />
        </span>
      )}
      {item.watched && !isContainer ? (
        <span title={t("Watched")} className="accent-gradient absolute top-2 right-2 flex size-6 items-center justify-center rounded-full text-white shadow">
          <Check size={14} strokeWidth={3} />
        </span>
      ) : isContainer && item.unwatchedCount > 0 ? (
        <span title={t("{n} unwatched", { n: item.unwatchedCount })} className="accent-gradient absolute top-2 right-2 min-w-6 rounded-full px-1.5 py-0.5 text-center text-xs font-bold text-white shadow">
          {item.unwatchedCount}
        </span>
      ) : null}
      {item.favorite && (
        <Heart size={15} fill="currentColor" className="absolute bottom-2 left-2 text-accent-2 drop-shadow" aria-label={t("Favourite")} />
      )}
      {progress != null && (
        <div className="absolute inset-x-2 bottom-2 h-1 overflow-hidden rounded-full bg-black/50">
          <div className="accent-gradient h-full" style={{ width: `${progress * 100}%` }} />
        </div>
      )}
    </>
  );
}

/** Where a card leads; local items open their detail page. */
export type LinkFor = (item: ItemSummary) => string;

export function PosterCard({ item, shape, onPlay, linkFor }: { item: ItemSummary; shape?: ArtShape; onPlay?: (item: ItemSummary) => void; linkFor?: LinkFor }) {
  return (
    <div className="group min-w-0">
      <Link to={linkFor ? linkFor(item) : `/item/${item.id}`} className="block rounded-xl focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent">
        <Artwork
          item={item}
          shape={shape}
          className="shadow-card ring-1 ring-line transition-[transform,box-shadow] duration-200 group-hover:-translate-y-1 group-hover:ring-accent/50"
        >
          <Badges item={item} />
          {onPlay && (
            <button
              type="button"
              aria-label={t("Play {title}", { title: item.title })}
              onClick={(e) => {
                e.preventDefault();
                onPlay(item);
              }}
              className="absolute top-1/2 left-1/2 flex size-12 -translate-1/2 scale-90 items-center justify-center rounded-full bg-black/60 text-white opacity-0 backdrop-blur transition-[opacity,transform] duration-150 group-hover:scale-100 group-hover:opacity-100 hover:bg-accent focus-visible:opacity-100"
            >
              <Play size={20} fill="currentColor" className="ml-0.5" />
            </button>
          )}
        </Artwork>
        <div className="mt-2.5 truncate text-sm font-medium" title={item.title}>{item.title}</div>
        <div className="truncate text-xs text-muted">{subtitleOf(item) || " "}</div>
      </Link>
    </div>
  );
}

const MIN_WIDTH: Record<ArtShape, string> = { poster: "150px", square: "160px", wide: "240px" };

export function MediaGrid({ items, shape, onPlay, linkFor }: { items: ItemSummary[]; shape?: ArtShape; onPlay?: (item: ItemSummary) => void; linkFor?: LinkFor }) {
  const s = shape ?? (items[0] ? artShape(items[0].kind) : "poster");
  return (
    <div className="grid gap-x-5 gap-y-7" style={{ gridTemplateColumns: `repeat(auto-fill, minmax(${MIN_WIDTH[s]}, 1fr))` }}>
      {items.map((i) => (
        <PosterCard key={i.id} item={i} shape={s} onPlay={onPlay} linkFor={linkFor} />
      ))}
    </div>
  );
}

/** A horizontally scrolling row of cards. */
export function MediaRow({ items, shape, onPlay }: { items: ItemSummary[]; shape?: ArtShape; onPlay?: (item: ItemSummary) => void }) {
  const s = shape ?? (items[0] ? artShape(items[0].kind) : "poster");
  const width = s === "wide" ? "w-64" : s === "square" ? "w-40" : "w-36";
  return (
    <div className="-mx-2 flex snap-x gap-4 overflow-x-auto px-2 pb-3 [scrollbar-width:thin]">
      {items.map((i) => (
        <div key={i.id} className={clsx("shrink-0 snap-start", width)}>
          <PosterCard item={i} shape={s} onPlay={onPlay} />
        </div>
      ))}
    </div>
  );
}
