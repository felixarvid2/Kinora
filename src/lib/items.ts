// Presentation helpers for library items.

import type { ItemKind, ItemSummary } from "@/types/api";
import { locale, t, tn } from "@/i18n";
import { formatTime } from "./format";

export const PLAYABLE_KINDS: ItemKind[] = ["movie", "episode", "track", "video"];

export function isPlayable(kind: ItemKind): boolean {
  return PLAYABLE_KINDS.includes(kind);
}

export type ArtShape = "poster" | "square" | "wide";

export function artShape(kind: ItemKind): ArtShape {
  if (kind === "album" || kind === "artist" || kind === "track") return "square";
  if (kind === "episode" || kind === "video") return "wide";
  return "poster";
}

/** "S01E03" / "S01E03–E04". */
export function episodeCode(i: Pick<ItemSummary, "seasonNumber" | "episodeNumber" | "episodeNumberEnd">): string {
  if (i.episodeNumber == null) return "";
  const s = String(i.seasonNumber ?? 1).padStart(2, "0");
  const e = String(i.episodeNumber).padStart(2, "0");
  const end = i.episodeNumberEnd != null && i.episodeNumberEnd !== i.episodeNumber ? `–E${String(i.episodeNumberEnd).padStart(2, "0")}` : "";
  return `S${s}E${e}${end}`;
}

/** "1 h 52 min", "44 min", "3:41" (tracks). */
export function formatRuntime(ms: number | null, kind?: ItemKind): string {
  if (!ms) return "";
  if (kind === "track" || ms < 60_000) return formatTime(ms / 1000);
  const min = Math.round(ms / 60_000);
  if (min < 60) return t("{m} min", { m: min });
  const h = Math.floor(min / 60);
  return min % 60 ? t("{h} h {m} min", { h, m: min % 60 }) : t("{h} h", { h });
}

/** "4K", "1080p", "720p", "SD". */
export function resolutionLabel(height: number | null): string | null {
  if (!height) return null;
  if (height >= 2000) return "4K";
  if (height >= 1400) return "1440p";
  if (height >= 1000) return "1080p";
  if (height >= 700) return "720p";
  if (height >= 560) return "576p";
  return "SD";
}

/** The second line under a card title. */
export function subtitleOf(i: ItemSummary): string {
  switch (i.kind) {
    case "episode":
      return [i.parentTitle, episodeCode(i)].filter(Boolean).join(" · ");
    case "season":
      return i.childCount ? tn(i.childCount, "{n} episode", "{n} episodes") : "";
    case "show":
      return [i.year, i.childCount ? tn(i.childCount, "{n} season", "{n} seasons") : ""].filter(Boolean).join(" · ");
    case "album":
      return [i.parentTitle, i.year].filter(Boolean).join(" · ");
    case "artist":
      return i.childCount ? tn(i.childCount, "{n} album", "{n} albums") : "";
    case "track":
      return i.parentTitle ?? "";
    default:
      return i.year ? String(i.year) : "";
  }
}

/** Fraction watched, for progress bars. */
export function progressOf(i: Pick<ItemSummary, "positionMs" | "runtimeMs">): number | null {
  if (!i.positionMs || !i.runtimeMs) return null;
  return Math.min(1, i.positionMs / i.runtimeMs);
}

/** Deterministic hue for generated artwork (FNV-1a over the title). */
export function hueOf(text: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return (h >>> 0) % 360;
}

/** A number with a fixed count of decimals, in the interface language (`1.5`, `1,5`). */
function decimal(v: number, digits: number): string {
  return v.toLocaleString(locale(), { minimumFractionDigits: digits, maximumFractionDigits: digits, useGrouping: false });
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = bytes / 1024;
  let u = 0;
  while (v >= 1024 && u < units.length - 1) {
    v /= 1024;
    u++;
  }
  return `${v >= 100 ? decimal(v, 0) : decimal(v, 1)} ${units[u]}`;
}

export function formatBitrate(bps: number | null): string {
  if (!bps) return "";
  return bps >= 1_000_000 ? `${decimal(bps / 1_000_000, 1)} Mb/s` : `${decimal(bps / 1000, 0)} kb/s`;
}
