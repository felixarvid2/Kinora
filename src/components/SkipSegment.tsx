import { useEffect, useState, type Ref } from "react";
import { isTv } from "@/lib/device";
import { FastForward } from "lucide-react";
import { t } from "@/i18n";
import { formatTime } from "@/lib/format";
import { requestMarkers } from "@/services/autoIntro";
import { useEpisodePreview } from "@/hooks/useEpisodePreview";
import { StreamPoster } from "./StreamPoster";
import { skipTarget } from "@/services/segments";
import { parseStreamLocation } from "@/services/streamResume";
import { usePlayer } from "@/stores/player";
import { useSettings } from "@/stores/settings";
import type { PlaybackSnapshot, StreamSegments } from "@/types/api";

export function SkipSegment({ s, className = "", controls = true, ref }: {
  s: PlaybackSnapshot; className?: string; controls?: boolean; ref?: Ref<HTMLButtonElement>;
}) {
  const online = useSettings((state) => state.settings?.metadata.online_lookup);
  const preview = useEpisodePreview(s);
  const send = usePlayer((state) => state.send);
  const [lookup, setLookup] = useState<{ location: string; markers: StreamSegments | null }>();
  const location = s.location ?? "";
  const key = parseStreamLocation(location);
  const query = online && key && /^tt\d{7,8}$/.test(key.itemId) ? location : "";
  useEffect(() => {
    if (!query) return;
    let active = true;
    void requestMarkers(query).then(markers => {
      if (active) setLookup({ location: query, markers });
    });
    return () => { active = false; };
  }, [query]);

  const loaded = query && lookup?.location === query;
  const jump = skipTarget(s, loaded ? lookup.markers : null, !!key?.episode);
  if (preview) {
    const { remaining, picture, title } = preview;
    return (
      <button key="cancel" data-cancel-autoplay autoFocus={isTv() && !document.querySelector('[role="dialog"],dialog[open]')} type="button"
        className={`inline-flex min-h-11 max-w-[min(90%,25rem)] items-center gap-3 rounded-xl border border-white/25 bg-black/90 px-3 py-2 text-left text-sm text-white shadow-lg ${className}`}
        onClick={preview.cancel}>
        {title && <StreamPoster captioned title={title} src={picture} className="aspect-video! w-24 shrink-0 phone:w-16" />}
        <span className="min-w-0">
          {title && <span className="block truncate text-xs text-white/85">{t("Next up")} · {title}</span>}
          <span className="block font-semibold">{t("Autoplay in {seconds} s · Cancel", { seconds: remaining })}</span>
          <span aria-hidden className="mt-1 block h-1 overflow-hidden rounded-full bg-white/25">
            <span className="accent-gradient block h-full" style={{ width: remaining * 10 + "%" }} />
          </span>
        </span>
      </button>
    );
  }
  if (!jump || (jump.estimate && (!controls || (query && !loaded)))) return null;
  const label = jump.kind === "intro" ? t("Skip intro") : t("Skip credits");
  return (
    <button ref={ref} type="button" className={`inline-flex min-h-11 items-center gap-2 rounded-xl border border-white/30 bg-black/80 px-4 text-sm font-semibold text-white shadow-lg hover:bg-black ${className}`}
      onClick={() => void send({ type: "seek_to", seconds: jump.seconds })}>
      <FastForward size={17} aria-hidden />
      {label}{jump.estimate && (jump.kind === "intro" ? " (+90 s)" : " → " + formatTime(jump.seconds))}
    </button>
  );
}
