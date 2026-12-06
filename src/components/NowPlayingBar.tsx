import { Link, useLocation } from "react-router";
import { Film, Music2 } from "lucide-react";
import { displayName } from "@/lib/format";
import { t } from "@/i18n";
import { isActive, usePlayer } from "@/stores/player";
import { SeekBar } from "./SeekBar";
import { AudioMenu, QueueMenu, SpeedMenu, SubtitleMenu, TransportButtons, VolumeControl } from "./PlayerControls";

/** Compact player shown at the bottom of every page while something plays. */
export function NowPlayingBar() {
  const s = usePlayer((p) => p.snapshot);
  const send = usePlayer((p) => p.send);
  const entry = usePlayer((p) => (p.queue?.current != null ? p.queue.entries[p.queue.current] : undefined));
  const { pathname } = useLocation();
  if (!isActive(s) || pathname === "/player") return null;
  const fromQueue = entry?.location === s.location ? entry : undefined;
  const title = fromQueue?.title || s.mediaTitle || displayName(s.location ?? "");
  const status = s.buffering ? t("Buffering…") : s.paused ? t("Paused") : t("Playing");
  return (
    <div className="grid h-20 shrink-0 grid-cols-[minmax(0,1fr)_minmax(0,2fr)_minmax(0,1fr)] items-center gap-6 border-t border-line bg-surface/90 px-5 backdrop-blur">
      <Link to="/player" className="flex min-w-0 items-center gap-3 rounded-lg p-1 hover:bg-surface-2">
        <div className="accent-gradient flex size-11 shrink-0 items-center justify-center rounded-lg text-white">
          {s.hasVideo ? <Film size={20} /> : <Music2 size={20} />}
        </div>
        <div className="min-w-0">
          <div className="truncate text-sm font-semibold">{title}</div>
          <div className="truncate text-xs text-muted">{fromQueue?.subtitle ? `${fromQueue.subtitle} · ${status}` : status}</div>
        </div>
      </Link>
      <div className="flex flex-col gap-1">
        <div className="flex justify-center">
          <TransportButtons s={s} />
        </div>
        <SeekBar position={s.position} duration={s.duration} chapters={s.chapters} onSeek={(seconds) => send({ type: "seek_to", seconds })} />
      </div>
      <div className="flex items-center justify-end gap-1">
        <QueueMenu />
        <SpeedMenu s={s} />
        <AudioMenu s={s} />
        <SubtitleMenu s={s} />
        <VolumeControl s={s} />
      </div>
    </div>
  );
}
