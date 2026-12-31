// The phone's storage in the browser preview and in tests.

import type { DeviceFolder } from "@/types/api";

const ROOT = "/storage/emulated/0";
const FOLDERS: Record<string, string[]> = {
  [ROOT]: ["Download/", "Movies/", "Music/"],
  [`${ROOT}/Download`]: ["backup.db", "list.m3u8", "notes.txt"],
  [`${ROOT}/Movies`]: ["Series/", "Heat (1995).mkv", "Heat (1995).sv.srt", "poster.jpg", "report.json"],
  [`${ROOT}/Movies/Series`]: [],
  [`${ROOT}/Music`]: ["song.flac"],
};

let allowed = false;

export function resetDevice(access = false) {
  allowed = access;
}

export function deviceCommand(command: string, args: Record<string, unknown>): unknown {
  switch (command) {
    case "app_update":
      return { status: "current" };
    case "storage_access":
      return allowed;
    case "ask_for_storage_access":
      allowed = true;
      // Android's page is gone again: the app is told that it is shown.
      setTimeout(() => window.dispatchEvent(new Event("focus")), 0);
      return null;
    case "watching":
      return null;
    case "browse_device": {
      const path = (args.path as string | undefined) ?? ROOT;
      const names = FOLDERS[path];
      if (!names) throw { kind: "not_found", message: `cannot open ${path}` };
      const top = path === ROOT;
      return {
        path,
        name: top ? "Internal storage" : path.split("/").pop()!,
        parent: top ? null : path.slice(0, path.lastIndexOf("/")),
        top,
        entries: names.map((n) => ({ name: n.replace("/", ""), path: `${path}/${n.replace("/", "")}`, isDir: n.endsWith("/"), size: n.endsWith("/") ? null : 1000 })),
      } satisfies DeviceFolder;
    }
    default:
      return undefined;
  }
}
