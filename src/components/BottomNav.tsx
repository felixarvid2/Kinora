import clsx from "clsx";
import { Menu } from "lucide-react";
import { Link, useLocation } from "react-router";
import { MAIN, SearchBox } from "./Sidebar";
import { msg, t } from "@/i18n";

const MORE = { to: "/more", label: msg("More"), icon: Menu };

/** Search, at the top of every page on a phone. */
export function TopBar() {
  return (
    <header className="flex shrink-0 items-center gap-2 border-b border-line bg-surface/60 px-3 py-2">
      <img src="/kinora.svg" alt="" className="size-8 shrink-0" />
      <div className="min-w-0 flex-1">
        <SearchBox />
      </div>
    </header>
  );
}

/** The main pages, at the bottom of a phone's screen; the rest is under More. */
export function BottomNav() {
  const { pathname } = useLocation();
  const main = MAIN.find((i) => i.to === pathname);
  // Pages opened from another (an item, a person, search) belong to no tab.
  const under = ["/more", "/collections", "/playlists", "/network", "/remote", "/downloads", "/plugins", "/settings"];
  const current = main?.to ?? (under.some((p) => pathname.startsWith(p)) ? "/more" : null);
  return (
    <nav aria-label={t("Main")} className="grid shrink-0 grid-cols-5 border-t border-line bg-surface">
      {[...MAIN, MORE].map((i) => (
        <Link
          key={i.to}
          to={i.to}
          aria-current={current === i.to ? "page" : undefined}
          className={clsx("flex h-14 min-w-0 flex-col items-center justify-center gap-1 text-[11px] font-medium", current === i.to ? "text-accent" : "text-muted")}
        >
          <i.icon size={21} aria-hidden />
          <span className="max-w-full truncate px-0.5">{t(i.label)}</span>
        </Link>
      ))}
    </nav>
  );
}
