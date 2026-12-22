// Default keyboard shortcuts. Kept in one table so a later settings screen
// can make them user-configurable (see ROADMAP.md, phase 8).

import type { PlayerCommand } from "@/types/api";
import { msg, t } from "@/i18n";

export interface Shortcut {
  keys: string[];
  /** English description; show it with `shortcutLabel()` (or `t(label)`). */
  label: string;
  /** Builds the command; receives the seek step and current values it needs. */
  command: (ctx: ShortcutContext) => PlayerCommand | "open" | "screenshot" | "fullscreen" | "next" | "previous" | "search" | null;
  /** Its Ctrl form also works while typing in a text field. */
  whileTyping?: boolean;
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
  { keys: [" ", "k"], label: msg("Play / pause"), command: () => ({ type: "toggle_pause" }) },
  { keys: ["ArrowLeft"], label: msg("Back by seek step"), command: (c) => ({ type: "seek_by", seconds: -c.seekStep }) },
  { keys: ["ArrowRight"], label: msg("Forward by seek step"), command: (c) => ({ type: "seek_by", seconds: c.seekStep }) },
  { keys: ["j"], label: msg("Back 60 seconds"), command: () => ({ type: "seek_by", seconds: -60 }) },
  { keys: ["l"], label: msg("Forward 60 seconds"), command: () => ({ type: "seek_by", seconds: 60 }) },
  { keys: ["ArrowUp"], label: msg("Volume up"), command: (c) => ({ type: "set_volume", volume: Math.min(150, c.volume + 5) }) },
  { keys: ["ArrowDown"], label: msg("Volume down"), command: (c) => ({ type: "set_volume", volume: Math.max(0, c.volume - 5) }) },
  { keys: ["m"], label: msg("Mute"), command: (c) => ({ type: "set_muted", muted: !c.muted }) },
  { keys: ["["], label: msg("Slower"), command: (c) => ({ type: "set_speed", speed: nextSpeed(c.speed, -1) }) },
  { keys: ["]"], label: msg("Faster"), command: (c) => ({ type: "set_speed", speed: nextSpeed(c.speed, 1) }) },
  { keys: ["Backspace"], label: msg("Normal speed"), command: () => ({ type: "set_speed", speed: 1 }) },
  { keys: ["."], label: msg("Next frame"), command: () => ({ type: "frame_step" }) },
  { keys: [","], label: msg("Previous frame"), command: () => ({ type: "frame_back_step" }) },
  { keys: ["PageDown"], label: msg("Next chapter"), command: () => ({ type: "step_chapter", delta: 1 }) },
  { keys: ["PageUp"], label: msg("Previous chapter"), command: () => ({ type: "step_chapter", delta: -1 }) },
  { keys: ["n"], label: msg("Next in queue"), command: () => "next" },
  { keys: ["p"], label: msg("Previous in queue (or restart)"), command: () => "previous" },
  { keys: ["b"], label: msg("A-B repeat (set A, set B, clear)"), command: () => ({ type: "cycle_ab_loop" }) },
  { keys: ["s"], label: msg("Screenshot"), command: () => "screenshot" },
  { keys: ["f"], label: msg("Fullscreen"), command: () => "fullscreen" },
  { keys: ["Ctrl+o"], label: msg("Open file"), command: () => "open" },
  { keys: ["/", "Ctrl+k"], label: msg("Search every library"), command: () => "search", whileTyping: true },
];

/** The shortcut's description in the interface language. */
export function shortcutLabel(s: Shortcut): string {
  return t(s.label);
}

/** Normalised key name for a keyboard event, e.g. `Ctrl+o`, `ArrowLeft`, ` `. */
export function keyOf(e: Pick<KeyboardEvent, "key" | "ctrlKey" | "metaKey"> & Partial<Pick<KeyboardEvent, "altKey">>): string {
  const key = e.key.length === 1 ? e.key.toLowerCase() : e.key;
  // Windows reports AltGr as Ctrl+Alt: on a Swedish or German keyboard that
  // is how [ and ] are typed.
  if (e.ctrlKey && e.altKey && key.length === 1) return key;
  return e.ctrlKey || e.metaKey ? `Ctrl+${key}` : key;
}

export function findShortcut(key: string): Shortcut | undefined {
  return SHORTCUTS.find((s) => s.keys.includes(key));
}

export function keyLabel(key: string): string {
  return ({ " ": "Space", ArrowLeft: "←", ArrowRight: "→", ArrowUp: "↑", ArrowDown: "↓" } as Record<string, string>)[key] ?? key;
}
