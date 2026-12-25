import { useState } from "react";
import { Play } from "lucide-react";
import { useLoad } from "@/hooks/useLoad";
import { t } from "@/i18n";
import { formatTime, relativeTime } from "@/lib/format";
import { artUrl, backend } from "@/services/backend";
import { archiveArtwork, resumeTitle, streamCard } from "@/services/resumeArtwork";
import { useSettings } from "@/stores/settings";
import type { PlaybackPosition } from "@/types/api";

export function ResumeCard({ position: p, onPlay }: { position: PlaybackPosition; onPlay: () => void }) {
  const [index, setIndex] = useState(0);
  const card = useLoad(async () => {
    const saved = await streamCard(p.location);
    const images = new Set(saved?.images);
    const archive = archiveArtwork(p.location);
    if (archive) images.add(archive);
    return { title: saved?.title || resumeTitle(p.location), images: [...images], cachedFilename: saved?.cachedFilename };
  }, [p.location]);
  const online = useSettings((s) => s.settings?.metadata.online_lookup);
  const image = online ? card.data?.images[index] : undefined;
  // Only decode a frame if all the catalogue pictures are missing or broken.
  const needFrame = !!card.data && online !== undefined && !image;
  const frame = useLoad(
    async () => needFrame ? artUrl(await backend.resumeThumbnail(p.location, card.data?.cachedFilename)) : null,
    [needFrame, p.location, card.data?.cachedFilename],
  );
  const [frameFailed, setFrameFailed] = useState(false);
  const src = image ?? (frameFailed ? null : frame.data);
  const pct = p.durationMs ? Math.min(100, (p.positionMs / p.durationMs) * 100) : 0;

  return (
    <button
      type="button"
      onClick={onPlay}
      className="group relative isolate flex h-44 min-w-0 flex-col justify-end overflow-hidden rounded-2xl border border-line bg-gradient-to-br from-surface-2 to-surface p-4 text-left transition-transform duration-200 hover:-translate-y-0.5 hover:border-accent/40"
    >
      {src && (
        <>
          <img
            key={src}
            src={src}
            alt=""
            loading="lazy"
            referrerPolicy="no-referrer"
            className="absolute inset-0 -z-20 size-full object-cover object-[center_33%]"
            onError={() => image ? setIndex(index + 1) : setFrameFailed(true)}
          />
          <span className="absolute inset-0 -z-10 bg-linear-to-t from-black/95 via-black/65 via-40% to-transparent" />
        </>
      )}
      <span className="absolute top-3 right-3 flex size-10 items-center justify-center rounded-full bg-black/55 text-white ring-1 ring-white/20 transition-colors group-hover:bg-black/80">
        <Play size={16} fill="currentColor" className="ml-0.5" />
      </span>
      <span className={`truncate font-semibold ${src ? "text-white" : ""}`}>{card.data?.title ?? resumeTitle(p.location)}</span>
      <span className={`mt-1 truncate text-xs ${src ? "text-white/85" : "text-muted"}`}>
        {p.durationMs
          ? t("{position} of {duration}", { position: formatTime(p.positionMs / 1000), duration: formatTime(p.durationMs / 1000) })
          : formatTime(p.positionMs / 1000)}{" "}
        · {relativeTime(p.updatedAt)}
      </span>
      <span className={`mt-3 h-1 overflow-hidden rounded-full ${src ? "bg-white/25" : "bg-surface-3"}`}>
        <span className="accent-gradient block h-full" style={{ width: `${pct}%` }} />
      </span>
    </button>
  );
}
