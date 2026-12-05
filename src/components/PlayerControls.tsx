// Transport controls and track/speed menus, shared by the Now Playing page
// and the mini player bar.

import {
  AudioLines,
  Captions,
  Gauge,
  ListMusic,
  Maximize,
  Pause,
  Play,
  Repeat,
  Repeat1,
  RotateCcw,
  RotateCw,
  Shuffle,
  SkipBack,
  SkipForward,
  Square,
  X,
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
  const queue = usePlayer((p) => p.queue);
  const big = size === "lg";
  const inQueue = (queue?.entries.length ?? 0) > 1;
  return (
    <div className="flex items-center gap-1.5">
      {inQueue && <IconButton icon={SkipBack} label="Previous (P)" onClick={() => void usePlayer.getState().previous()} />}
      <IconButton icon={RotateCcw} label="Back 10 seconds" onClick={() => send({ type: "seek_by", seconds: -10 })} />
      <button
        type="button"
        aria-label={s.paused ? "Play" : "Pause"}
        title={s.paused ? "Play" : "Pause"}
        onClick={() => send({ type: "toggle_pause" })}
        className={`accent-gradient flex items-center justify-center rounded-full text-white shadow-[0_10px_30px_-12px_var(--k-accent)] transition-transform hover:scale-105 active:scale-95 ${big ? "size-14" : "size-10"}`}
      >
        {s.paused ? <Play size={big ? 24 : 18} fill="currentColor" className="ml-0.5" /> : <Pause size={big ? 24 : 18} fill="currentColor" />}
      </button>
      <IconButton icon={RotateCw} label="Forward 10 seconds" onClick={() => send({ type: "seek_by", seconds: 10 })} />
      {inQueue && <IconButton icon={SkipForward} label="Next (N)" disabled={!queue?.hasNext} onClick={() => void usePlayer.getState().queueCommand({ type: "next" })} />}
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

const REPEAT_NEXT = { off: "all", all: "one", one: "off" } as const;

/** The play queue: what plays next, with jump, remove, shuffle and repeat. */
export function QueueMenu() {
  const queue = usePlayer((p) => p.queue);
  const run = usePlayer((p) => p.queueCommand);
  const entries = queue?.entries ?? [];
  const current = queue?.current ?? null;
  const repeat = queue?.repeat ?? "off";
  return (
    <Popover trigger={(open, toggle) => <IconButton icon={ListMusic} label="Queue" active={open} onClick={toggle} disabled={!entries.length} />}>
      {(close) => (
        <div className="w-80" aria-label="Play queue">
          <div className="flex items-center gap-1 px-1 pb-1">
            <span className="flex-1 px-1.5 pt-1 text-[11px] font-semibold tracking-[0.08em] text-faint uppercase">
              Queue · {entries.length}
            </span>
            <IconButton icon={Shuffle} label="Shuffle upcoming" size={15} onClick={() => void run({ type: "shuffle" })} />
            <IconButton
              icon={repeat === "one" ? Repeat1 : Repeat}
              label={repeat === "off" ? "Repeat: off" : repeat === "all" ? "Repeat: all" : "Repeat: one"}
              active={repeat !== "off"}
              size={15}
              onClick={() => void run({ type: "set_repeat", mode: REPEAT_NEXT[repeat] })}
            />
          </div>
          <ol className="flex flex-col">
            {entries.map((e, i) => (
              <li key={`${i}-${e.location}`} className="group flex items-center gap-1">
                <button
                  type="button"
                  aria-current={i === current ? "true" : undefined}
                  onClick={() => {
                    void run({ type: "jump", index: i });
                    close();
                  }}
                  className={`flex min-w-0 flex-1 items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-left transition-colors ${i === current ? "bg-accent-soft text-fg" : "text-muted hover:bg-surface-3 hover:text-fg"}`}
                >
                  <span className="w-5 shrink-0 text-right text-xs tabular-nums text-faint">{i === current ? "▶" : i + 1}</span>
                  <span className="min-w-0 flex-1">
                    <span className="block truncate text-sm">{e.title}</span>
                    {e.subtitle && <span className="block truncate text-xs text-faint">{e.subtitle}</span>}
                  </span>
                </button>
                {i !== current && (
                  <IconButton icon={X} label={`Remove ${e.title} from the queue`} size={13} className="opacity-0 group-hover:opacity-100 focus:opacity-100" onClick={() => void run({ type: "remove", index: i })} />
                )}
              </li>
            ))}
          </ol>
          {entries.length > 1 && (
            <button type="button" className="mt-1 w-full rounded-lg px-2.5 py-1.5 text-left text-xs text-faint hover:bg-surface-3 hover:text-fg" onClick={() => void run({ type: "clear_upcoming" })}>
              Clear upcoming
            </button>
          )}
        </div>
      )}
    </Popover>
  );
}
