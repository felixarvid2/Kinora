// Transport controls and track/speed menus, shared by the Now Playing page
// and the mini player bar.

import {
  AudioLines,
  Captions,
  Gauge,
  Maximize,
  Pause,
  Play,
  SkipBack,
  SkipForward,
  Square,
  Volume1,
  Volume2,
  VolumeX,
} from "lucide-react";
import type { PlaybackSnapshot } from "@/types/api";
import { trackLabel } from "@/lib/format";
import { usePlayer } from "@/stores/player";
import { pickSubtitleFile } from "@/services/backend";
import { toggleFullscreen } from "@/hooks/usePlayerShortcuts";
import { IconButton } from "./ui";
import { MenuItem, MenuLabel, Popover } from "./Popover";

const SPEEDS = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 1.75, 2, 3];

export function TransportButtons({ s, size = "md" }: { s: PlaybackSnapshot; size?: "md" | "lg" }) {
  const send = usePlayer((p) => p.send);
  const big = size === "lg";
  return (
    <div className="flex items-center gap-1.5">
      <IconButton icon={SkipBack} label="Back 10 seconds" onClick={() => send({ type: "seek_by", seconds: -10 })} />
      <button
        type="button"
        aria-label={s.paused ? "Play" : "Pause"}
        title={s.paused ? "Play" : "Pause"}
        onClick={() => send({ type: "toggle_pause" })}
        className={`accent-gradient flex items-center justify-center rounded-full text-white shadow-[0_10px_30px_-12px_var(--k-accent)] transition-transform hover:scale-105 active:scale-95 ${big ? "size-14" : "size-10"}`}
      >
        {s.paused ? <Play size={big ? 24 : 18} fill="currentColor" className="ml-0.5" /> : <Pause size={big ? 24 : 18} fill="currentColor" />}
      </button>
      <IconButton icon={SkipForward} label="Forward 10 seconds" onClick={() => send({ type: "seek_by", seconds: 10 })} />
      <IconButton icon={Square} label="Stop" size={15} onClick={() => send({ type: "stop" })} />
    </div>
  );
}

export function VolumeControl({ s }: { s: PlaybackSnapshot }) {
  const send = usePlayer((p) => p.send);
  const Icon = s.muted || s.volume === 0 ? VolumeX : s.volume < 50 ? Volume1 : Volume2;
  return (
    <div className="flex items-center gap-1">
      <IconButton icon={Icon} label={s.muted ? "Unmute" : "Mute"} onClick={() => send({ type: "set_muted", muted: !s.muted })} />
      <input
        type="range"
        aria-label="Volume"
        min={0}
        max={150}
        step={1}
        value={s.muted ? 0 : s.volume}
        onChange={(e) => send({ type: "set_volume", volume: Number(e.target.value) })}
        className="h-1 w-24 cursor-pointer accent-[var(--k-accent)]"
      />
      <span className="w-9 text-right text-xs tabular-nums text-muted">{Math.round(s.muted ? 0 : s.volume)}</span>
    </div>
  );
}

export function AudioMenu({ s }: { s: PlaybackSnapshot }) {
  const send = usePlayer((p) => p.send);
  const tracks = s.tracks.filter((t) => t.kind === "audio");
  return (
    <Popover trigger={(open, toggle) => <IconButton icon={AudioLines} label="Audio track" active={open} onClick={toggle} disabled={!tracks.length} />}>
      {(close) => (
        <>
          <MenuLabel>Audio</MenuLabel>
          {tracks.map((t) => (
            <MenuItem key={t.id} selected={s.audioTrack === t.id} onClick={() => { void send({ type: "set_audio_track", id: t.id }); close(); }}>
              {trackLabel(t)}
            </MenuItem>
          ))}
          {s.audioDevices.length > 1 && (
            <>
              <MenuLabel>Output device</MenuLabel>
              {s.audioDevices.map((d) => (
                <MenuItem key={d.name} selected={s.audioDevice === d.name} onClick={() => { void send({ type: "set_audio_device", name: d.name }); close(); }}>
                  {d.description || d.name}
                </MenuItem>
              ))}
            </>
          )}
        </>
      )}
    </Popover>
  );
}

export function SubtitleMenu({ s }: { s: PlaybackSnapshot }) {
  const send = usePlayer((p) => p.send);
  const tracks = s.tracks.filter((t) => t.kind === "subtitle");
  return (
    <Popover trigger={(open, toggle) => <IconButton icon={Captions} label="Subtitles" active={open || s.subtitleTrack !== null} onClick={toggle} disabled={!s.hasVideo} />}>
      {(close) => (
        <>
          <MenuLabel>Subtitles</MenuLabel>
          <MenuItem selected={s.subtitleTrack === null} onClick={() => { void send({ type: "set_subtitle_track", id: null }); close(); }}>
            Off
          </MenuItem>
          {tracks.map((t) => (
            <MenuItem key={t.id} selected={s.subtitleTrack === t.id} onClick={() => { void send({ type: "set_subtitle_track", id: t.id }); close(); }}>
              {trackLabel(t)}
            </MenuItem>
          ))}
          <div className="my-1 border-t border-line" />
          <MenuItem
            onClick={async () => {
              close();
              const path = await pickSubtitleFile();
              if (path) await send({ type: "add_subtitle", path });
            }}
          >
            Load subtitle file…
          </MenuItem>
        </>
      )}
    </Popover>
  );
}

export function SpeedMenu({ s }: { s: PlaybackSnapshot }) {
  const send = usePlayer((p) => p.send);
  return (
    <Popover trigger={(open, toggle) => (
      <button
        type="button"
        onClick={toggle}
        aria-label="Playback speed"
        title="Playback speed"
        className={`inline-flex h-9 items-center gap-1.5 rounded-lg px-2.5 text-xs font-semibold tabular-nums transition-colors ${open || s.speed !== 1 ? "bg-accent-soft text-accent" : "text-muted hover:bg-surface-2 hover:text-fg"}`}
      >
        <Gauge size={16} /> {s.speed.toFixed(2).replace(/\.?0+$/, "")}×
      </button>
    )}>
      {(close) => (
        <>
          <MenuLabel>Speed</MenuLabel>
          {SPEEDS.map((v) => (
            <MenuItem key={v} selected={Math.abs(s.speed - v) < 1e-6} onClick={() => { void send({ type: "set_speed", speed: v }); close(); }}>
              {v === 1 ? "Normal" : `${v}×`}
            </MenuItem>
          ))}
        </>
      )}
    </Popover>
  );
}

export function FullscreenButton() {
  return <IconButton icon={Maximize} label="Fullscreen (F)" onClick={() => void toggleFullscreen()} />;
}
