import { useNavigate, useParams } from "react-router";
import { UserRound } from "lucide-react";
import { Button, EmptyState, ErrorState, Section } from "@/components/ui";
import { MediaGrid } from "@/components/Media";
import { artUrl, backend } from "@/services/backend";
import { hueOf } from "@/lib/items";
import { isMissing, useLoad } from "@/hooks/useLoad";
import { usePlayItem } from "@/hooks/usePlayItem";
import { useScans } from "@/stores/scans";
import { msg, t, tn } from "@/i18n";

const ROLE_LABELS: Record<string, string> = {
  actor: msg("Cast"),
  director: msg("Director"),
  writer: msg("Writer"),
  producer: msg("Producer"),
  composer: msg("Music"),
  creator: msg("Creator"),
  artist: msg("Artist"),
};

export function roleLabel(role: string): string {
  return role
    .split(", ")
    .map((r) => (ROLE_LABELS[r] ? t(ROLE_LABELS[r]) : r))
    .join(", ");
}

/** A photo, or initials on a colour derived from the name. */
export function PersonAvatar({ name, photo, size = "size-24" }: { name: string; photo: string | null; size?: string }) {
  const src = artUrl(photo);
  const initials = name
    .split(/\s+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((w) => w[0]!.toUpperCase())
    .join("");
  const hue = hueOf(name);
  return src ? (
    <img src={src} alt="" className={`${size} shrink-0 rounded-full object-cover`} />
  ) : (
    <span
      aria-hidden
      className={`${size} flex shrink-0 items-center justify-center rounded-full font-semibold text-white/90`}
      style={{ background: `linear-gradient(150deg, hsl(${hue} 45% 38%), hsl(${(hue + 40) % 360} 40% 22%))`, fontSize: size === "size-24" ? "1.75rem" : "0.8rem" }}
    >
      {initials}
    </span>
  );
}

/** Groups in this order; an item with several roles appears under its first. */
const GROUP_ORDER = ["actor", "director", "creator", "writer", "producer", "composer", "artist"];

export function PersonPage() {
  const id = Number(useParams().id);
  const revision = useScans((s) => s.revision);
  const navigate = useNavigate();
  const play = usePlayItem();
  const { data: person, error, reload } = useLoad(() => backend.person(id), [id, revision]);

  if (isMissing(error)) {
    return (
      <EmptyState page icon={UserRound} title={t("Person not found")} action={<Button onClick={() => navigate(-1)}>{t("Back")}</Button>}>
        {t("Nothing in your libraries credits this person any more.")}
      </EmptyState>
    );
  }
  if (!person) return error && <ErrorState page error={error} onRetry={reload} />;
  const groups = GROUP_ORDER.map((role) => ({
    role,
    items: person.credits.filter((c) => c.role.split(", ")[0] === role).map((c) => c.item),
  })).filter((g) => g.items.length);
  const roles = [...new Set(person.credits.flatMap((c) => c.role.split(", ")))];
  return (
    <article className="animate-fade-up">
      <header className="mb-10 flex items-center gap-6">
        <PersonAvatar name={person.name} photo={person.photoPath} />
        <div>
          <h1 className="font-display text-3xl font-semibold tracking-tight">{person.name}</h1>
          <p className="mt-1.5 text-sm text-muted">
            {roles.map((r) => `${roleLabel(r)} · `).join("")}
            {tn(person.credits.length, "{n} title in your libraries", "{n} titles in your libraries")}
          </p>
          {person.provider === "tmdb" && person.externalId && (
            <a className="mt-2 inline-block text-xs text-faint underline hover:text-muted" href={`https://www.themoviedb.org/person/${person.externalId}`} target="_blank" rel="noreferrer">
              {t("View on TMDB")}
            </a>
          )}
        </div>
      </header>
      {error && <ErrorState error={error} onRetry={reload} />}
      {groups.length === 0 && (
        <EmptyState icon={UserRound} title={t("Nothing here yet")} action={<Button onClick={() => navigate(-1)}>{t("Back")}</Button>}>
          {t("Nothing in your libraries credits this person any more.")}
        </EmptyState>
      )}
      {groups.map((g) => (
        <Section key={g.role} title={g.role === "actor" ? t("Appears in") : roleLabel(g.role)}>
          <MediaGrid items={g.items} onPlay={(i) => void play(i)} />
        </Section>
      ))}
    </article>
  );
}
