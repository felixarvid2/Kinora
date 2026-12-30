// Artwork, cards, rows and grids for library items.

import clsx from "clsx";
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { Link } from "react-router";
import { Check, Disc3, Heart, Mic2, Play, TriangleAlert } from "lucide-react";
import type { ItemSummary } from "@/types/api";
import { useNextLocal } from "@/hooks/useNextLocal";
import { usePlayItem } from "@/hooks/usePlayItem";
import { episodeCode } from "@/lib/items";
import { artUrl } from "@/services/backend";
import { artShape, hueOf, progressOf, subtitleOf, type ArtShape } from "@/lib/items";
import { isTv, usePhone } from "@/lib/device";
import { TV_POSTER, useSettings } from "@/stores/settings";
import { t } from "@/i18n";
import { previewOnFocus } from "@/lib/tvPreview";

const ASPECT: Record<ArtShape, string> = { poster: "aspect-[2/3]", square: "aspect-square", wide: "aspect-video" };

/** Artwork, or a generated title card when there is none (or it fails to load). */
export function Artwork({ item, shape, className, children }: { item: ItemSummary; shape?: ArtShape; className?: string; children?: ReactNode }) {
  const s = shape ?? artShape(item.kind);
  const conceal = useSettings(s => s.settings?.interface.hide_spoilers && item.kind === "episode" && !item.watched);
  const src = conceal ? null : artUrl(item.poster);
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
      <Link data-tv-card="" onFocus={event => {
        if (!isTv() || (item.kind === "episode" && !item.watched && useSettings.getState().settings?.interface.hide_spoilers)) return;
        previewOnFocus(event, {
          title: item.title, detail: subtitleOf(item), description: item.overview,
          artwork: artUrl(item.backdrop ?? item.poster),
          localId: !linkFor && !item.missing && ["movie", "episode"].includes(item.kind) ? item.id : undefined,
        });
      }} to={linkFor ? linkFor(item) : `/item/${item.id}`} className="block rounded-xl focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent">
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
              className="absolute top-1/2 left-1/2 flex size-12 -translate-1/2 scale-90 items-center justify-center rounded-full bg-black/60 text-white opacity-0 backdrop-blur transition-[opacity,transform] duration-150 group-hover:scale-100 group-hover:opacity-100 hover:bg-accent focus-visible:opacity-100 touch:hidden"
            >
              <Play size={20} fill="currentColor" className="ml-0.5" />
            </button>
          )}
        </Artwork>
        <div className="mt-2.5 truncate text-sm font-medium" title={item.title}>{item.title}</div>
        <div className="truncate text-xs text-muted">{subtitleOf(item) || " "}</div>
      </Link>
      {item.kind === "show" && !linkFor && <div className="h-11 pt-1"><NextLocal key={item.id} show={item} /></div>}
    </div>
  );
}

export function NextLocal({ show }: { show: Pick<ItemSummary, "id" | "unwatchedCount"> }) {
  const data = useNextLocal(show);
  const play = usePlayItem();
  if (!data) return null;
  return <button type="button" className="flex min-h-10 w-full items-center gap-1.5 rounded-lg bg-surface-2 px-2 text-xs font-semibold text-accent hover:bg-accent-soft"
    aria-label={t("Play next episode") + " · " + episodeCode(data)} onClick={() => void play(data)}>
    <Play size={15} aria-hidden />{episodeCode(data)}
  </button>;
}

const MIN_WIDTH: Record<ArtShape, number> = { poster: 150, square: 160, wide: 240 };
/** On a phone: three posters, or two covers, beside each other. */
const MIN_WIDTH_PHONE: Record<ArtShape, number> = { poster: 100, square: 140, wide: 160 };
function useMinWidth(s: ArtShape) {
  const phone = usePhone();
  const size = useSettings(x => x.settings?.interface.poster_size ?? "medium");
  if (isTv()) return Math.round(TV_POSTER[size] * (s === "wide" ? 1.65 : 1));
  return (phone ? MIN_WIDTH_PHONE : MIN_WIDTH)[s];
}

export function MediaGrid({ items, shape, onPlay, linkFor }: { items: ItemSummary[]; shape?: ArtShape; onPlay?: (item: ItemSummary) => void; linkFor?: LinkFor }) {
  const s = shape ?? (items[0] ? artShape(items[0].kind) : "poster");
  const minWidth = useMinWidth(s);
  return (
    <div data-tv-grid="media" className="grid gap-x-5 gap-y-7 phone:gap-x-3 phone:gap-y-5" style={{ gridTemplateColumns: `repeat(auto-fill, minmax(${minWidth}px, 1fr))` }}>
      {items.map((i) => (
        <PosterCard key={i.id} item={i} shape={s} onPlay={onPlay} linkFor={linkFor} />
      ))}
    </div>
  );
}

/** Rows rendered above and below the visible ones. */
const OVERSCAN_ROWS = 4;

/** The nearest scrolling ancestor (the app's `main`), or the window. */
function scrollParent(el: HTMLElement): HTMLElement | null {
  for (let p = el.parentElement; p; p = p.parentElement) {
    if (/(auto|scroll)/.test(getComputedStyle(p).overflowY)) return p;
  }
  return null;
}

/**
 * A grid for long lists: the same layout as {@link MediaGrid}, but only the
 * rows near the viewport are in the page, so a library of tens of thousands
 * of items scrolls as lightly as a short one. Column count follows the same
 * `auto-fill` rule; the row height is measured from a rendered card. Tabbing
 * works because the browser scrolls the focused card into view, which
 * renders the rows after it.
 */
export function VirtualMediaGrid({ items, shape, onPlay, linkFor }: { items: ItemSummary[]; shape?: ArtShape; onPlay?: (item: ItemSummary) => void; linkFor?: LinkFor }) {
  const s = shape ?? (items[0] ? artShape(items[0].kind) : "poster");
  const outer = useRef<HTMLDivElement>(null);
  const grid = useRef<HTMLDivElement>(null);
  const [box, setBox] = useState({ width: 0, gapX: 20, gapY: 28, rowHeight: 0 });
  const [view, setView] = useState({ top: 0, height: typeof window === "undefined" ? 800 : window.innerHeight });

  const minWidth = useMinWidth(s);
  const columns = box.width > 0 ? Math.max(1, Math.floor((box.width + box.gapX) / (minWidth + box.gapX))) : 1;
  // Until a card is measured, guess from the artwork's shape.
  const cardWidth = box.width > 0 ? (box.width - box.gapX * (columns - 1)) / columns : minWidth;
  const ratio = s === "poster" ? 1.5 : s === "square" ? 1 : 9 / 16;
  const rowHeight = box.rowHeight || cardWidth * ratio + 48;
  const stride = rowHeight + box.gapY;
  const rows = Math.ceil(items.length / columns);
  const first = Math.max(0, Math.floor(view.top / stride) - OVERSCAN_ROWS);
  const last = Math.min(rows, Math.ceil((view.top + view.height) / stride) + OVERSCAN_ROWS);

  // Width and gaps of the grid, and the height of its first card.
  useLayoutEffect(() => {
    const el = outer.current;
    const g = grid.current;
    if (!el || !g) return;
    const measure = () => {
      const style = getComputedStyle(g);
      const card = g.firstElementChild as HTMLElement | null;
      const next = {
        width: el.clientWidth,
        gapX: parseFloat(style.columnGap) || 0,
        gapY: parseFloat(style.rowGap) || 0,
        rowHeight: card ? card.getBoundingClientRect().height : 0,
      };
      setBox((b) => (b.width === next.width && b.gapX === next.gapX && b.gapY === next.gapY && Math.abs(b.rowHeight - next.rowHeight) < 0.5 ? b : next));
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const seen = new ResizeObserver(measure);
    seen.observe(el);
    if (g.firstElementChild) seen.observe(g.firstElementChild);
    return () => seen.disconnect();
  }, [items.length > 0, first]);

  // Which part of the grid the scroller shows.
  useEffect(() => {
    const el = outer.current;
    if (!el) return;
    const scroller = scrollParent(el);
    const update = () => {
      const top = el.getBoundingClientRect().top;
      const viewTop = scroller ? scroller.getBoundingClientRect().top : 0;
      const height = scroller ? scroller.clientHeight : window.innerHeight;
      const next = { top: Math.max(0, viewTop - top), height };
      setView((v) => (Math.abs(v.top - next.top) < 1 && v.height === next.height ? v : next));
    };
    update();
    const target: HTMLElement | Window = scroller ?? window;
    target.addEventListener("scroll", update, { passive: true });
    window.addEventListener("resize", update);
    return () => {
      target.removeEventListener("scroll", update);
      window.removeEventListener("resize", update);
    };
  }, []);

  return (
    <div ref={outer} style={{ height: rows > 0 ? rows * stride - box.gapY : 0, position: "relative" }}>
      <div
        ref={grid} data-tv-grid="media"
        className="grid gap-x-5 gap-y-7 phone:gap-x-3 phone:gap-y-5"
        style={{ gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))`, transform: `translateY(${first * stride}px)` }}
      >
        {items.slice(first * columns, last * columns).map((i) => (
          <PosterCard key={i.id} item={i} shape={s} onPlay={onPlay} linkFor={linkFor} />
        ))}
      </div>
    </div>
  );
}

/** A horizontally scrolling row of cards. */
export function MediaRow({ items, shape, onPlay, linkFor }: { linkFor?: LinkFor; items: ItemSummary[]; shape?: ArtShape; onPlay?: (item: ItemSummary) => void }) {
  const s = shape ?? (items[0] ? artShape(items[0].kind) : "poster");
  const width = s === "wide" ? "w-64" : s === "square" ? "w-40" : "w-36";
  return (
    <div data-tv-row={s} className="-mx-2 flex snap-x gap-4 overflow-x-auto px-2 pb-3 [scrollbar-width:thin]">
      {items.map((i) => (
        <div key={i.id} className={clsx("shrink-0 snap-start", width)}>
          <PosterCard item={i} shape={s} onPlay={onPlay} linkFor={linkFor} />
        </div>
      ))}
    </div>
  );
}
