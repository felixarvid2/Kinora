// Default keyboard shortcuts. Kept in one table so a later settings screen
// can make them user-configurable (see ROADMAP.md, phase 8).

import type { PlayerCommand } from "@/types/api";

export interface Shortcut {
  keys: string[];
  label: string;
  /** Builds the command; receives the seek step and current values it needs. */
  command: (ctx: ShortcutContext) => PlayerCommand | "open" | "screenshot" | "fullscreen" | "next" | "previous" | null;
}

export interface ShortcutContext {
  seekStep: number;
  volume: number;
  muted: boolean;
  speed: number;
  fullscreen: boolean;
}

const SPEEDS = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 1.75, 2, 3, 4];

export function nextSpeed(current: number, dir: 1 | -1): number {
  const idx = SPEEDS.findIndex((s) => s >= current - 1e-6);
  const base = idx === -1 ? SPEEDS.length - 1 : idx;
  const exact = Math.abs((SPEEDS[base] ?? 1) - current) < 1e-6;
  const next = dir === 1 ? (exact ? base + 1 : base) : base - 1;
  return SPEEDS[Math.min(SPEEDS.length - 1, Math.max(0, next))] ?? 1;
}

export const SHORTCUTS: Shortcut[] = [
  { keys: [" ", "k"], label: "Play / pause", command: () => ({ type: "toggle_pause" }) },
  { keys: ["ArrowLeft"], label: "Back by seek step", command: (c) => ({ type: "seek_by", seconds: -c.seekStep }) },
  { keys: ["ArrowRight"], label: "Forward by seek step", command: (c) => ({ type: "seek_by", seconds: c.seekStep }) },
  { keys: ["j"], label: "Back 60 seconds", command: () => ({ type: "seek_by", seconds: -60 }) },
  { keys: ["l"], label: "Forward 60 seconds", command: () => ({ type: "seek_by", seconds: 60 }) },
  { keys: ["ArrowUp"], label: "Volume up", command: (c) => ({ type: "set_volume", volume: Math.min(150, c.volume + 5) }) },
  { keys: ["ArrowDown"], label: "Volume down", command: (c) => ({ type: "set_volume", volume: Math.max(0, c.volume - 5) }) },
  { keys: ["m"], label: "Mute", command: (c) => ({ type: "set_muted", muted: !c.muted }) },
  { keys: ["["], label: "Slower", command: (c) => ({ type: "set_speed", speed: nextSpeed(c.speed, -1) }) },
  { keys: ["]"], label: "Faster", command: (c) => ({ type: "set_speed", speed: nextSpeed(c.speed, 1) }) },
  { keys: ["Backspace"], label: "Normal speed", command: () => ({ type: "set_speed", speed: 1 }) },
  { keys: ["."], label: "Next frame", command: () => ({ type: "frame_step" }) },
  { keys: [","], label: "Previous frame", command: () => ({ type: "frame_back_step" }) },
  { keys: ["PageDown"], label: "Next chapter", command: () => ({ type: "step_chapter", delta: 1 }) },
  { keys: ["PageUp"], label: "Previous chapter", command: () => ({ type: "step_chapter", delta: -1 }) },
  { keys: ["n"], label: "Next in queue", command: () => "next" },
  { keys: ["p"], label: "Previous in queue (or restart)", command: () => "previous" },
  { keys: ["b"], label: "A-B repeat (set A, set B, clear)", command: () => ({ type: "cycle_ab_loop" }) },
  { keys: ["s"], label: "Screenshot", command: () => "screenshot" },
  { keys: ["f"], label: "Fullscreen", command: () => "fullscreen" },
  { keys: ["Ctrl+o"], label: "Open file", command: () => "open" },
];

/** Normalised key name for a keyboard event, e.g. `Ctrl+o`, `ArrowLeft`, ` `. */
export function keyOf(e: Pick<KeyboardEvent, "key" | "ctrlKey" | "metaKey">): string {
  const key = e.key.length === 1 ? e.key.toLowerCase() : e.key;
  return e.ctrlKey || e.metaKey ? `Ctrl+${key}` : key;
}

export function findShortcut(key: string): Shortcut | undefined {
  return SHORTCUTS.find((s) => s.keys.includes(key));
}

export function keyLabel(key: string): string {
  return ({ " ": "Space", ArrowLeft: "←", ArrowRight: "→", ArrowUp: "↑", ArrowDown: "↓" } as Record<string, string>)[key] ?? key;
}
