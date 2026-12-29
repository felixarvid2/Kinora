import { sameAudioLanguage } from "@/services/episodeAudio";
import { Tv, Volume2 } from "lucide-react";
import { t } from "@/i18n";
import type { CatalogMeta } from "@/services/openStreams";
import { StreamPoster } from "./StreamPoster";

function SpokenAudio({ languages }: { languages: string[] }) {
  const names = [
    languages.some(lang => sameAudioLanguage(lang, "sv")) && t("Swedish"),
    languages.some(lang => sameAudioLanguage(lang, "en")) && t("English"),
  ].filter(Boolean);
  return names.length ? (
    <span className="mt-1 flex items-center gap-1 text-xs text-accent">
      <Volume2 size={13} aria-hidden />{names.join(" · ")}
    </span>
  ) : null;
}

export function StreamGrid({ metas, label, onOpen, showAudio }: {
  showAudio?: boolean;
  metas: CatalogMeta[];
  label: string;
  onOpen: (item: CatalogMeta, button: HTMLButtonElement) => void;
}) {
  return (
    <ul
      aria-label={label}
      className="grid gap-x-5 gap-y-7"
      style={{ gridTemplateColumns: "repeat(auto-fill, minmax(158px, 1fr))" }}
    >
      {metas.map((m) => (
        <li key={m.type + "/" + m.id} className="min-w-0">
          <button
            type="button"
            onClick={(event) => onOpen(m, event.currentTarget)}
            aria-label={t("Open {title}", { title: m.name })}
            className="group block w-full rounded-xl text-left focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
          >
            <StreamPoster
              src={m.poster}
              title={m.name}
              className="shadow-card ring-1 ring-line transition-[transform,box-shadow] duration-200 group-hover:-translate-y-1 group-hover:ring-accent/50"
            />
            <span className="mt-2.5 flex items-center gap-1.5 text-sm font-medium">
              {m.type === "series" && <Tv size={13} className="shrink-0 text-accent" aria-hidden />}
              <span className="truncate" title={m.name}>
                {m.name}
              </span>
            </span>
            <span className="block truncate text-xs text-muted">{m.releaseInfo || "\u00a0"}</span>
            {showAudio && m.audioLanguages && <SpokenAudio languages={m.audioLanguages} />}
          </button>
        </li>
      ))}
    </ul>
  );
}
