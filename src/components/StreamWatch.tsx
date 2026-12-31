import { useShallow } from "zustand/react/shallow";
import { useEffect, useMemo } from "react";
import { useScans } from "@/stores/scans";
import { Check } from "lucide-react";
import { useLoad } from "@/hooks/useLoad";
import { t } from "@/i18n";
import { formatTime } from "@/lib/format";
import { backend, on } from "@/services/backend";
import { isActive, usePlayer } from "@/stores/player";
import type { StreamProgress } from "@/types/api";

// Load all seasons together, including completed plays older than Recent history.
export function useStreamProgress(title: string) {
  const revision = useScans(s => s.revision);
  const { data, error, reload } = useLoad(() => backend.streamProgress(title), [title, revision]);
  useEffect(() => {
    const off = on<string>("player://stream-progress", (location) => {
      if (location === title || location.startsWith(title + "/")) void reload();
    });
    return () => { void off.then((stop) => stop()); };
  }, [title, reload]);
  const progress = useMemo(() => new Map(data?.map((row) => [row.location, row])), [data]);
  return { progress, ready: !!data || !!error, error };
}

export function StreamWatch({ location, saved }: { location: string; saved?: StreamProgress }) {
  const active = usePlayer(useShallow(({ snapshot }) =>
    isActive(snapshot) && snapshot.location === location
      ? { position: Math.floor(snapshot.position), duration: snapshot.duration }
      : null,
  ));
  const seconds = active ? active.position : (saved?.positionMs ?? 0) / 1000;
  const duration = active?.duration ?? (saved?.durationMs ?? 0) / 1000;
  const watched = saved?.watched;
  if (!watched && seconds < 1) return null;
  const time = duration > 0
    ? t("{position} of {duration}", { position: formatTime(seconds), duration: formatTime(duration) })
    : formatTime(seconds);
  return (
    <span className="flex shrink-0 items-center gap-2">
      {seconds >= 1 && (
        <span className="flex flex-col gap-1 text-[11px] whitespace-nowrap text-muted tabular-nums">
          {time}
          {duration > 0 && (
            <span className="h-1 overflow-hidden rounded-full bg-white/15">
              <span className="accent-gradient block h-full rounded-full" style={{ width: Math.min(100, seconds / duration * 100) + "%" }} />
            </span>
          )}
        </span>
      )}
      {watched && (
        <span role="img" aria-label={t("Watched")} title={t("Watched")} className="flex size-5 items-center justify-center rounded-full bg-emerald-400 text-emerald-950">
          <Check size={14} strokeWidth={3} aria-hidden />
        </span>
      )}
    </span>
  );
}
