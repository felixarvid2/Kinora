import { create } from "zustand";
import { backend } from "./backend";
import type { AppSettings, ProfileEntry, ProfileValue } from "@/types/api";

export const useProfileRevision = create<{ value: number }>(() => ({ value: 0 }));
export function profileChanged() {
  useProfileRevision.setState(state => ({value: state.value + 1}));
}

export function profileKeyFor(location: string | null) {
  if (!location) return;
  const root = location.replace(/\/\d+\/\d+$/, "");
  if (/^kinora-stream:\/\/v1\/org\.kinora\.open-streams\/(series|movie)\/(tt\d{5,12}|ia%3A[\w.-]{1,100})$/.test(root)) return root;
}

type Queued = Extract<ProfileValue, {kind: "queue"}> & {rank: number};

export function orderedQueue(entries: ProfileEntry[]) {
  return entries.map(e => e.value).filter((v): v is Queued => v.kind === "queue" && v.rank !== null)
    .sort((a, b) => a.rank - b.rank || (a.location < b.location ? -1 : 1));
}

export function languages(s: AppSettings): ProfileValue {
  return { kind: "languages", audio: s.playback.audio_languages,
    subtitles: s.subtitles.languages, autoSelect: s.subtitles.auto_select };
}

// Ensure a sync started immediately after a track change sees that change.
// Storage is local even when the optional network exchange is disabled.
let pending: Promise<void> = Promise.resolve();
export function flushProfile() { return pending; }
export function saveProfile(values: ProfileValue[]) {
  const operation = pending.then(() => backend.saveProfileValues(values)).then(() => {
    window.dispatchEvent(new Event("kinora-profile-saved"));
  });
  pending = operation.catch(() => {});
  return operation;
}

export async function saveQueue(values: ProfileValue[]) {
  await saveProfile(values);
  profileChanged();
}
