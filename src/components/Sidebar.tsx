import clsx from "clsx";
import {
  Clapperboard,
  Download,
  FolderHeart,
  Globe,
  House,
  ListMusic,
  type LucideIcon,
  Music,
  Puzzle,
  Search,
  Settings,
  Tv,
  CirclePlay,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { NavLink, useLocation, useNavigate, useSearchParams } from "react-router";
import { isActive, usePlayer } from "@/stores/player";
import { msg, t } from "@/i18n";

interface NavItem {
  to: string;
  label: string;
  icon: LucideIcon;
}

const MAIN: NavItem[] = [
  { to: "/", label: msg("Home"), icon: House },
  { to: "/movies", label: msg("Movies"), icon: Clapperboard },
  { to: "/tv", label: msg("TV Shows"), icon: Tv },
  { to: "/music", label: msg("Music"), icon: Music },
];
const ORGANISE: NavItem[] = [
  { to: "/collections", label: msg("Collections"), icon: FolderHeart },
  { to: "/playlists", label: msg("Playlists"), icon: ListMusic },
];
const SOURCES: NavItem[] = [
  { to: "/network", label: msg("Network"), icon: Globe },
  { to: "/downloads", label: msg("Downloads"), icon: Download },
  { to: "/plugins", label: msg("Plugins"), icon: Puzzle },
];

function Item({ item }: { item: NavItem }) {
  return (
    <NavLink
      to={item.to}
      end={item.to === "/"}
      className={({ isActive }) =>
        clsx(
          "group relative flex h-9 items-center gap-3 rounded-lg px-3 text-sm font-medium transition-colors duration-150",
          isActive ? "bg-surface-2 text-fg" : "text-muted hover:bg-surface-2/60 hover:text-fg",
        )
      }
    >
      {({ isActive }) => (
        <>
          {isActive && <span className="accent-gradient absolute top-2 bottom-2 left-0 w-[3px] rounded-full" />}
          <item.icon size={17} strokeWidth={2} className={clsx(isActive && "text-accent")} aria-hidden />
          {t(item.label)}
        </>
      )}
    </NavLink>
  );
}

function Group({ title, items }: { title?: string; items: NavItem[] }) {
  return (
    <div className="flex flex-col gap-0.5">
      {title && <div className="mb-1 px-3 text-[11px] font-semibold tracking-[0.08em] text-faint uppercase">{title}</div>}
      {items.map((i) => (
        <Item key={i.to} item={i} />
      ))}
    </div>
  );
}

/** Search box: results update as you type; `/` or Ctrl+K focuses it. */
function SearchBox() {
  const navigate = useNavigate();
  const location = useLocation();
  const [params] = useSearchParams();
  const onSearchPage = location.pathname === "/search";
  const [text, setText] = useState(onSearchPage ? (params.get("q") ?? "") : "");
  const ref = useRef<HTMLInputElement>(null);
  // Leaving the results page clears the box; arriving from a link fills it.
  useEffect(() => {
    if (!onSearchPage) setText("");
    else setText(params.get("q") ?? "");
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [onSearchPage]);
  useEffect(() => {
    if (!text.trim()) return;
    const timer = setTimeout(() => navigate(`/search?q=${encodeURIComponent(text.trim())}`, { replace: onSearchPage }), 250);
    return () => clearTimeout(timer);
  }, [text, navigate, onSearchPage]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const typing = e.target instanceof HTMLElement && (e.target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(e.target.tagName));
      if ((e.key === "/" && !typing) || ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k")) {
        e.preventDefault();
        ref.current?.focus();
        ref.current?.select();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  return (
    <label className="relative mx-1 block">
      <Search size={15} className="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-faint" aria-hidden />
      <input
        ref={ref}
        type="search"
        aria-label={t("Search all libraries")}
        placeholder={t("Search")}
        value={text}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            setText("");
            ref.current?.blur();
          }
        }}
        className="h-9 w-full rounded-lg border border-line bg-surface-2/70 pr-3 pl-9 text-sm text-fg outline-none placeholder:text-faint focus:border-accent"
      />
      {!text && <kbd className="pointer-events-none absolute top-1/2 right-2.5 -translate-y-1/2 rounded border border-line px-1.5 text-[10px] text-faint">/</kbd>}
    </label>
  );
}

export function Sidebar() {
  const playing = isActive(usePlayer((s) => s.snapshot));
  return (
    <nav aria-label={t("Main")} className="flex w-60 shrink-0 flex-col gap-7 border-r border-line bg-surface/60 px-3 pt-5 pb-4">
      <div className="flex items-center gap-2.5 px-3">
        <img src="/kinora.svg" alt="" className="size-8" />
        <span className="font-display text-xl font-semibold tracking-tight">Kinora</span>
      </div>
      <SearchBox />
      <Group items={MAIN} />
      <Group title={t("Organise")} items={ORGANISE} />
      <Group title={t("Sources")} items={SOURCES} />
      <div className="mt-auto flex flex-col gap-0.5">
        {playing && <Item item={{ to: "/player", label: msg("Now Playing"), icon: CirclePlay }} />}
        <Item item={{ to: "/settings", label: msg("Settings"), icon: Settings }} />
      </div>
    </nav>
  );
}
