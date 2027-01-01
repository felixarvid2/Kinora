// Transport controls and track/speed menus, shared by the Now Playing page
// and the mini player bar.

import { useState } from "react";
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
import { TrackName, TrackSamples, TrackScope, trackSummary } from "./TrackOptions";
import { locale, t } from "@/i18n";
import { rememberExternal, usePlayer } from "@/stores/player";
import { pickSubtitleFile } from "@/services/backend";
import { toggleFullscreen } from "@/hooks/usePlayerShortcuts";
import { FindSubtitlesDialog } from "./FindSubtitles";
import { SubtitleTools } from "./SubtitleTools";
import { IconButton, Select } from "./ui";
import { AudioMode } from "./AudioMode";
import { MenuItem, MenuLabel, Popover } from "./Popover";

const SPEEDS = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 1.75, 2, 3];

/** `1.25`, `2`: a playback speed with at most two decimals, in the interface language. */
function speedText(speed: number): string {
  return speed.toLocaleString(locale(), { maximumFractionDigits: 2, useGrouping: false });
}

export function TransportButtons({ s, size = "md" }: { s: PlaybackSnapshot; size?: "md" | "lg" }) {
  const send = usePlayer((p) => p.send);
  const queue = usePlayer((p) => p.queue);
  const big = size === "lg";
  const inQueue = !s.castDevice && (queue?.entries.length ?? 0) > 1;
  return (
    <div className="flex items-center gap-1.5">
      {inQueue && <IconButton icon={SkipBack} label={t("Previous (P)")} onClick={() => void usePlayer.getState().previous()} />}
      <IconButton icon={RotateCcw} label={t("Back 10 seconds")} onClick={() => send({ type: "seek_by", seconds: -10 })} />
      <button
        type="button"
        aria-label={s.paused ? t("Play") : t("Pause")}
        title={s.paused ? t("Play") : t("Pause")}
        onClick={() => send({ type: "toggle_pause" })}
        className={`accent-gradient flex items-center justify-center rounded-full text-white shadow-[0_10px_30px_-12px_var(--k-accent)] transition-transform hover:scale-105 active:scale-95 ${big ? "size-14" : "size-10"}`}
      >
        {s.paused ? <Play size={big ? 24 : 18} fill="currentColor" className="ml-0.5" /> : <Pause size={big ? 24 : 18} fill="currentColor" />}
      </button>
      <IconButton icon={RotateCw} label={t("Forward 10 seconds")} onClick={() => send({ type: "seek_by", seconds: 10 })} />
      {inQueue && <IconButton icon={SkipForward} label={t("Next (N)")} disabled={!queue?.hasNext} onClick={() => void usePlayer.getState().queueCommand({ type: "next" })} />}
      {!s.castDevice && <IconButton icon={Square} label={t("Stop")} size={15} onClick={() => send({ type: "stop" })} />}
    </div>
  );
}

export function VolumeControl({ s }: { s: PlaybackSnapshot }) {
  const send = usePlayer((p) => p.send);
  const Icon = s.muted || s.volume === 0 ? VolumeX : s.volume < 50 ? Volume1 : Volume2;
  return (
    <div className="flex items-center gap-1">
      <IconButton icon={Icon} label={s.muted ? t("Unmute") : t("Mute")} onClick={() => send({ type: "set_muted", muted: !s.muted })} />
      <input
        type="range"
        aria-label={t("Volume")}
        min={0}
        max={s.castDevice ? 100 : 150}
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
  const tracks = s.tracks.filter((track) => track.kind === "audio" && (!s.castDevice || !track.external));
  return (
    <Popover trigger={(open, toggle) => <IconButton icon={AudioLines} label={t("Audio track")} active={open} onClick={toggle} disabled={!tracks.length || (!!s.castDevice && s.buffering)} />}>
      {(close) => (
        <>
          <MenuLabel>{t("Audio")}</MenuLabel>
          <TrackScope s={s} />
          <TrackSamples s={s} kind="audio" />
          {tracks.map((track) => (
            <MenuItem key={track.id} selected={s.audioTrack === track.id} onClick={() => { void send({ type: "set_audio_track", id: track.id }); close(); }}>
              <TrackName track={track} />
            </MenuItem>
          ))}
          {!s.castDevice && <>
            <MenuLabel>{t("Listening mode")}</MenuLabel>
            <div className="px-2.5 pb-2"><AudioMode /></div>
          </>}
          {!s.castDevice && s.audioDevices.length > 1 && (
            <>
              <MenuLabel>{t("Output device")}</MenuLabel>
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
  const tracks = s.tracks.filter((track) => track.kind === "subtitle");
  const [finding, setFinding] = useState(false);
  const [tools, setTools] = useState(false);
  return (
    <>
    <FindSubtitlesDialog open={finding} onClose={() => setFinding(false)} />
    {tools && !s.castDevice && <SubtitleTools s={s} onClose={() => setTools(false)} />}
    <Popover trigger={(open, toggle) => <IconButton icon={Captions} label={t("Subtitles")} active={open || s.subtitleTrack !== null} onClick={toggle} disabled={!s.hasVideo || (!!s.castDevice && s.buffering)} />}>
      {(close) => (
        <>
          <MenuLabel>{t("Subtitles")}</MenuLabel>
          <TrackScope s={s} />
          <TrackSamples s={s} kind="subtitle" />
          {tracks.some((track) => track.hearingImpaired || /\b(SDH|CC)\b/i.test(track.title ?? "")) &&
            <p className="px-3 pb-2 text-xs text-muted">{t("SDH and CC include sounds and speaker names.")}</p>}
          <MenuItem selected={s.subtitleTrack === null} onClick={() => { void send({ type: "set_subtitle_track", id: null }); close(); }}>
            {t("Off")}
          </MenuItem>
          {tracks.map((track) => (
            <MenuItem key={track.id} selected={s.subtitleTrack === track.id} onClick={() => { void send({ type: "set_subtitle_track", id: track.id }); close(); }}>
              <TrackName track={track} />
            </MenuItem>
          ))}
          {!s.castDevice && <>
          <div className="my-1 border-t border-line" />
          {s.subtitleTrack != null && <MenuItem onClick={() => { close(); setTools(true); }}>
            {t("Subtitle timing and translation")}
          </MenuItem>}
          {s.subtitleTrack != null && tracks.length > 1 && <>
            <MenuLabel>{t("Second subtitle")}</MenuLabel>
            <div className="max-w-80 px-2.5 pb-2 [&>select]:max-w-full">
              <Select label={t("Second subtitle")} value={String(s.secondarySubtitleTrack ?? "")}
                onChange={v => { void send({ type: "set_secondary_subtitle_track", id: v ? Number(v) : null }); close(); }}
                options={[{ value: "", label: t("Off") }, ...tracks.filter(track => track.id !== s.subtitleTrack)
                  .map(track => ({ value: String(track.id), label: trackSummary(track) + " · #" + track.id }))]} />
            </div>
          </>}
          <MenuItem
            onClick={async () => {
              close();
              const path = await pickSubtitleFile();
              if (path && usePlayer.getState().snapshot?.location === s.location) {
                await send({ type: "add_subtitle", path });
                void rememberExternal(s, false);
              }
            }}
          >
            {t("Load subtitle file…")}
          </MenuItem>
          <MenuItem
            onClick={() => {
              close();
              setFinding(true);
            }}
          >
            {t("Find subtitles…")}
          </MenuItem>
          </>}
        </>
      )}
    </Popover>
    </>
  );
}

export function SpeedMenu({ s }: { s: PlaybackSnapshot }) {
  const send = usePlayer((p) => p.send);
  return (
    <Popover trigger={(open, toggle) => (
      <button
        type="button"
        onClick={toggle}
        aria-label={t("Playback speed")}
        title={t("Playback speed")}
        className={`inline-flex h-9 items-center gap-1.5 rounded-lg px-2.5 text-xs font-semibold tabular-nums transition-colors ${open || s.speed !== 1 ? "bg-accent-soft text-accent" : "text-muted hover:bg-surface-2 hover:text-fg"}`}
      >
        <Gauge size={16} /> {speedText(s.speed)}×
      </button>
    )}>
      {(close) => (
        <>
          <MenuLabel>{t("Speed")}</MenuLabel>
          {SPEEDS.map((v) => (
            <MenuItem key={v} selected={Math.abs(s.speed - v) < 1e-6} onClick={() => { void send({ type: "set_speed", speed: v }); close(); }}>
              {v === 1 ? t("Normal") : `${speedText(v)}×`}
            </MenuItem>
          ))}
        </>
      )}
    </Popover>
  );
}

export function FullscreenButton() {
  return <IconButton icon={Maximize} label={t("Fullscreen (F)")} onClick={() => void toggleFullscreen()} />;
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
    <Popover trigger={(open, toggle) => <IconButton icon={ListMusic} label={t("Queue")} active={open} onClick={toggle} disabled={!entries.length} />}>
      {(close) => (
        <div className="w-80 phone:w-full" aria-label={t("Play queue")}>
          <div className="flex items-center gap-1 px-1 pb-1">
            <span className="flex-1 px-1.5 pt-1 text-[11px] font-semibold tracking-[0.08em] text-faint uppercase">
              {t("Queue · {n}", { n: entries.length })}
            </span>
            <IconButton icon={Shuffle} label={t("Shuffle upcoming")} size={15} onClick={() => void run({ type: "shuffle" })} />
            <IconButton
              icon={repeat === "one" ? Repeat1 : Repeat}
              label={repeat === "off" ? t("Repeat: off") : repeat === "all" ? t("Repeat: all") : t("Repeat: one")}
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
                  <IconButton icon={X} label={t("Remove {title} from the queue", { title: e.title })} size={13} className="opacity-0 group-hover:opacity-100 focus:opacity-100 touch:opacity-100" onClick={() => void run({ type: "remove", index: i })} />
                )}
              </li>
            ))}
          </ol>
          {entries.length > 1 && (
            <button type="button" className="mt-1 w-full rounded-lg px-2.5 py-1.5 text-left text-xs text-faint hover:bg-surface-3 hover:text-fg" onClick={() => void run({ type: "clear_upcoming" })}>
              {t("Clear upcoming")}
            </button>
          )}
        </div>
      )}
    </Popover>
  );
}
