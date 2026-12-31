import clsx from "clsx";
import {
  Clapperboard,
  Download,
  FolderHeart,
  Globe,
  House,
  ListMusic,
  Mic,
  type LucideIcon,
  Music,
  Popcorn,
  Puzzle,
  Search,
  Settings,
  Smartphone,
  Tv,
  CirclePlay,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { NavLink, useLocation, useNavigate, useSearchParams } from "react-router";
import { SEARCH_BOX_ID } from "@/hooks/usePlayerShortcuts";
import { isActive, usePlayer } from "@/stores/player";
import { msg, t } from "@/i18n";
import { BrowseSearch } from "./BrowseSearch";
import { isTv } from "@/lib/device";
import { useBack } from "@/lib/back";
import { leaveRail } from "@/lib/remote";
import { backend } from "@/services/backend";
import { useConnectedPhone, disconnectPhone } from "@/stores/phoneRemote";
import { toast } from "@/stores/toasts";

const noVoice = () => toast.info(t("Voice search is unavailable on this TV. Use the search field instead."));

export interface NavItem {
  to: string;
  label: string;
  icon: LucideIcon;
}

const MUSIC: NavItem = { to: "/music", label: msg("Music"), icon: Music };
const STREAMS: NavItem = { to: "/streams", label: msg("Streams"), icon: Popcorn };

const MAIN: NavItem[] = [
  { to: "/", label: msg("Home"), icon: House },
  { to: "/movies", label: msg("Movies"), icon: Clapperboard },
  { to: "/tv", label: msg("TV Shows"), icon: Tv },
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

const SETTINGS: NavItem = { to: "/settings", label: msg("Settings"), icon: Settings };

export const PHONE_MAIN = [...MAIN, STREAMS];
export const MORE_GROUPS = [
  { title: msg("Organise"), items: ORGANISE },
  { title: msg("Sources"), items: [MUSIC, ...SOURCES] },
  { title: null, items: [SETTINGS] },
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
          <span className="nav-label">{t(item.label)}</span>
        </>
      )}
    </NavLink>
  );
}

function Group({ title, items }: { title?: string; items: NavItem[] }) {
  return (
    <div className="flex flex-col gap-0.5">
      {title && <div className="mb-1 px-3 text-[11px] font-semibold tracking-[0.08em] text-faint uppercase tv:hidden">{title}</div>}
      {items.map((i) => (
        <Item key={i.to} item={i} />
      ))}
    </div>
  );
}

/** Search box: results update as you type; `/` or Ctrl+K focuses it. */
export function SearchBox() {
  const navigate = useNavigate();
  const location = useLocation();
  const [params] = useSearchParams();
  const onSearchPage = location.pathname === "/search";
  const [text, setText] = useState(onSearchPage ? (params.get("q") ?? "") : "");
  const ref = useRef<HTMLInputElement>(null);
  const submitted = useRef<string | null>(null);
  // Leaving the results page clears the box; arriving from a link fills it.
  useEffect(() => {
    const query = onSearchPage ? params.get("q") ?? "" : "";
    // A lazy results page can finish navigating after the next keystroke.
    if (!onSearchPage || query !== submitted.current) setText(query);
    submitted.current = null;
  }, [onSearchPage, params]);
  useEffect(() => {
    // A repeat navigation to the current query would cancel a pending
    // navigation to a result whose page module is still loading.
    if (!text.trim() || (onSearchPage && params.get("q") === text.trim())) return;
    const timer = setTimeout(() => {
      submitted.current = text.trim();
      navigate("/search?q=" + encodeURIComponent(text.trim()), { replace: onSearchPage });
    }, 100);
    return () => clearTimeout(timer);
  }, [text, navigate, onSearchPage, params]);
  if (isTv()) return (
    <div className="relative">
      <Search size={20} className="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-accent" aria-hidden />
      <BrowseSearch id={SEARCH_BOX_ID} label={t("Search all libraries")} value={text} onChange={setText}
        className="h-10 w-full pl-11! pr-2" />
    </div>
  );
  return (
    <label className="relative mx-1 block">
      <Search size={15} className="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-faint" aria-hidden />
      <input
        id={SEARCH_BOX_ID}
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
      {!text && <kbd className="pointer-events-none absolute top-1/2 right-2.5 -translate-y-1/2 rounded border border-line px-1.5 text-[10px] text-faint phone:hidden tv:hidden">/</kbd>}
    </label>
  );
}

export function Sidebar() {
  const phone = useConnectedPhone(s => s.id);
  const playing = usePlayer((s) => isActive(s.snapshot));
  const [expanded, setExpanded] = useState(false);
  useBack(expanded, () => { leaveRail(); });
  return (
    <div className="contents tv:relative tv:block tv:w-18 tv:shrink-0">
    <nav aria-label={t("Main")} data-tv-rail={isTv() ? "" : undefined}
      onFocus={isTv() ? () => setExpanded(true) : undefined}
      onBlur={isTv() ? (event) => {
        if (!event.currentTarget.contains(event.relatedTarget)) setExpanded(false);
      } : undefined}
      className="flex w-60 shrink-0 flex-col gap-7 overflow-y-auto border-r border-line bg-surface/60 px-3 pt-5 pb-4">
      <div className="flex items-center gap-2.5 px-3">
        <img src="/kinora.svg" alt="" className="size-8" />
        <span className="nav-label font-display text-xl font-semibold tracking-tight">Kinora</span>
      </div>
      <SearchBox />
      {isTv() && <button type="button" className="flex items-center gap-3 rounded-lg px-3 text-muted"
        onClick={() => void backend.tvVoiceSearch().then(ok => { if (!ok) noVoice(); }, noVoice)}>
        <Mic aria-hidden /><span className="nav-label">{t("Voice search")}</span>
      </button>}
      <Group items={[...MAIN, MUSIC]} />
      <Group title={t("Organise")} items={ORGANISE} />
      <Group title={t("Sources")} items={[STREAMS, ...SOURCES]} />
      <div className="mt-auto flex flex-col gap-0.5">
        {playing && <Item item={{ to: "/player", label: msg("Now Playing"), icon: CirclePlay }} />}
        {phone && isTv() && <button type="button" className="flex items-center gap-3 rounded-lg px-3 text-accent"
          onClick={() => void disconnectPhone(phone)}>
          <Smartphone aria-hidden /><span className="nav-label">{t("Disconnect phone")}</span>
        </button>}
        <Item item={SETTINGS} />
      </div>
    </nav>
    </div>
  );
}
