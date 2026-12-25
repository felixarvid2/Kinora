import { useEffect, useState } from "react";
import { FastForward } from "lucide-react";
import { t } from "@/i18n";
import { formatTime } from "@/lib/format";
import { backend } from "@/services/backend";
import { skipTarget } from "@/services/segments";
import { parseStreamLocation } from "@/services/streamResume";
import { usePlayer } from "@/stores/player";
import { useSettings } from "@/stores/settings";
import type { PlaybackSnapshot, StreamSegments } from "@/types/api";

export function SkipSegment({ s, className = "", controls = true }: {
  s: PlaybackSnapshot; className?: string; controls?: boolean;
}) {
  const online = useSettings((state) => state.settings?.metadata.online_lookup);
  const send = usePlayer((state) => state.send);
  const [lookup, setLookup] = useState<{ location: string; markers: StreamSegments | null }>();
  const location = s.location ?? "";
  const key = parseStreamLocation(location);
  const query = online && key && /^tt\d{7,8}$/.test(key.itemId) ? location : "";
  useEffect(() => {
    const item = parseStreamLocation(query);
    if (!item) return;
    let active = true;
    const ep = item.episode;
    void backend.streamSegments(item.itemId, ep && [ep.season, ep.episode])
      .catch(() => null).then((markers) => {
        if (active) setLookup({ location: query, markers });
      });
    return () => { active = false; };
  }, [query]);

  const loaded = query && lookup?.location === query;
  const jump = skipTarget(s, loaded ? lookup.markers : null, !!key?.episode);
  if (!jump || (jump.estimate && (!controls || (query && !loaded)))) return null;
  const label = jump.kind === "intro" ? t("Skip intro") : t("Skip credits");
  return (
    <button type="button" className={`inline-flex min-h-11 items-center gap-2 rounded-xl border border-white/30 bg-black/80 px-4 text-sm font-semibold text-white shadow-lg hover:bg-black ${className}`}
      onClick={() => void send({ type: "seek_to", seconds: jump.seconds })}>
      <FastForward size={17} aria-hidden />
      {label}{jump.estimate && (jump.kind === "intro" ? " (+90 s)" : " → " + formatTime(jump.seconds))}
    </button>
  );
}
