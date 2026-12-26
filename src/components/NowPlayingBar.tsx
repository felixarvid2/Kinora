import { useShallow } from "zustand/react/shallow";
import { Link, useLocation } from "react-router";
import { Film, Music2, Pause, Play, SkipForward } from "lucide-react";
import { displayName } from "@/lib/format";
import { t } from "@/i18n";
import { usePhone } from "@/lib/device";
import { isActive, usePlayer } from "@/stores/player";
import { SeekBar } from "./SeekBar";
import { IconButton } from "./ui";
import { AudioMenu, QueueMenu, SpeedMenu, SubtitleMenu, TransportButtons, VolumeControl } from "./PlayerControls";

/** Compact player shown at the bottom of every page while something plays. */
export function NowPlayingBar() {
  const { pathname } = useLocation();
  const phone = usePhone();
  const s = usePlayer(useShallow(({ snapshot }) => {
    if (pathname === "/player" || !isActive(snapshot)) return null;
    if (!phone) return snapshot;
    const { location, mediaTitle, castDevice, buffering, paused, hasVideo } = snapshot;
    return { location, mediaTitle, castDevice, buffering, paused, hasVideo };
  }));
  const send = usePlayer((p) => p.send);
  const entry = usePlayer((p) => (p.queue?.current != null ? p.queue.entries[p.queue.current] : undefined));
  const hasNext = usePlayer((p) => p.queue?.hasNext ?? false);
  if (!s) return null;
  const fromQueue = entry?.location === s.location ? entry : undefined;
  const title = fromQueue?.title || s.mediaTitle || displayName(s.location ?? "");
  const status = s.castDevice ? t("Casting to {device}", { device: s.castDevice }) : s.buffering ? t("Buffering…") : s.paused ? t("Paused") : t("Playing");
  if (!("position" in s)) {
    return (
      <div className="relative flex h-16 shrink-0 items-center gap-1 border-t border-line bg-surface pr-2 pl-3">
        <PhoneProgress />
        <Link to="/player" aria-label={t("Now playing")} className="flex min-w-0 flex-1 items-center gap-3">
          <span className="accent-gradient flex size-10 shrink-0 items-center justify-center rounded-lg text-white">
            {s.hasVideo ? <Film size={18} /> : <Music2 size={18} />}
          </span>
          <span className="min-w-0">
            <span className="block truncate text-sm font-semibold">{title}</span>
            <span className="block truncate text-xs text-muted">{fromQueue?.subtitle || status}</span>
          </span>
        </Link>
        <IconButton className="size-12" size={22} icon={s.paused ? Play : Pause} label={s.paused ? t("Play") : t("Pause")} onClick={() => send({ type: "toggle_pause" })} />
        {hasNext && <IconButton className="size-12" size={22} icon={SkipForward} label={t("Next")} onClick={() => void usePlayer.getState().queueCommand({ type: "next" })} />}
      </div>
    );
  }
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
        {!s.castDevice && <>
          <SpeedMenu s={s} />
          <AudioMenu s={s} />
          <SubtitleMenu s={s} />
        </>}
        <VolumeControl s={s} />
      </div>
    </div>
  );
}

// On a phone, only this thin line moves as the player clock ticks.
function PhoneProgress() {
  const width = usePlayer(({ snapshot: s }) =>
    s?.duration ? Math.min(100, Math.round(1000 * s.position / s.duration) / 10) : 0,
  );
  return (
    <div className="absolute inset-x-0 top-0 h-0.5 bg-surface-3" aria-hidden>
      <div className="accent-gradient h-full" style={{ width: width + "%" }} />
    </div>
  );
}
