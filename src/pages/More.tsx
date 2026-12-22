import { ChevronRight } from "lucide-react";
import { Link } from "react-router";
import { ORGANISE, SETTINGS, SOURCES } from "@/components/Sidebar";
import { PageHeader } from "@/components/ui";
import { msg, t } from "@/i18n";

const GROUPS = [
  { title: msg("Organise"), items: ORGANISE },
  { title: msg("Sources"), items: SOURCES },
  { title: null, items: [SETTINGS] },
];

/** The pages that have no place in a phone's bottom bar. */
export function MorePage() {
  return (
    <>
      <PageHeader title={t("More")} />
      {GROUPS.map((g) => (
        <section key={g.title ?? ""} className="mb-6">
          {g.title && <h2 className="mb-2 px-1 text-[11px] font-semibold tracking-[0.08em] text-faint uppercase">{t(g.title)}</h2>}
          <ul className="divide-y divide-line overflow-hidden rounded-2xl border border-line bg-surface">
            {g.items.map((i) => (
              <li key={i.to}>
                <Link to={i.to} className="flex h-14 items-center gap-4 px-4 text-sm font-medium hover:bg-surface-2">
                  <i.icon size={20} className="text-accent" aria-hidden />
                  <span className="flex-1">{t(i.label)}</span>
                  <ChevronRight size={18} className="text-faint" aria-hidden />
                </Link>
              </li>
            ))}
          </ul>
        </section>
      ))}
    </>
  );
}
