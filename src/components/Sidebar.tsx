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
  Settings,
  Tv,
  CirclePlay,
} from "lucide-react";
import { NavLink } from "react-router";
import { isActive, usePlayer } from "@/stores/player";

interface NavItem {
  to: string;
  label: string;
  icon: LucideIcon;
}

const MAIN: NavItem[] = [
  { to: "/", label: "Home", icon: House },
  { to: "/movies", label: "Movies", icon: Clapperboard },
  { to: "/tv", label: "TV Shows", icon: Tv },
  { to: "/music", label: "Music", icon: Music },
];
const ORGANISE: NavItem[] = [
  { to: "/collections", label: "Collections", icon: FolderHeart },
  { to: "/playlists", label: "Playlists", icon: ListMusic },
];
const SOURCES: NavItem[] = [
  { to: "/network", label: "Network", icon: Globe },
  { to: "/downloads", label: "Downloads", icon: Download },
  { to: "/plugins", label: "Plugins", icon: Puzzle },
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
          {item.label}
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

export function Sidebar() {
  const playing = isActive(usePlayer((s) => s.snapshot));
  return (
    <nav aria-label="Main" className="flex w-60 shrink-0 flex-col gap-7 border-r border-line bg-surface/60 px-3 pt-5 pb-4">
      <div className="flex items-center gap-2.5 px-3">
        <img src="/kinora.svg" alt="" className="size-8" />
        <span className="font-display text-xl font-semibold tracking-tight">Kinora</span>
      </div>
      <Group items={MAIN} />
      <Group title="Organise" items={ORGANISE} />
      <Group title="Sources" items={SOURCES} />
      <div className="mt-auto flex flex-col gap-0.5">
        {playing && <Item item={{ to: "/player", label: "Now Playing", icon: CirclePlay }} />}
        <Item item={{ to: "/settings", label: "Settings", icon: Settings }} />
      </div>
    </nav>
  );
}
