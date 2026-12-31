// Asking for a file or folder on the phone. The system's own picker only
// gives access to single documents, without the subtitles beside a film, so
// Kinora has its own (`components/DevicePicker.tsx`).

import { create } from "zustand";

export interface PickRequest {
  mode: "file" | "folder" | "save";
  title: string;
  /** Files to show, without the dot; every file when left out. */
  extensions?: string[];
  /** The suggested name in `save` mode. */
  name?: string;
  /** Match exports that never overwrite an existing file. */
  newFileOnly?: boolean;
}

interface DevicePickerStore {
  request: PickRequest | null;
  answer: (path: string | null) => void;
}

let resolve: ((path: string | null) => void) | undefined;

export const useDevicePicker = create<DevicePickerStore>((set) => ({
  request: null,
  answer: (path) => {
    set({ request: null });
    resolve?.(path);
    resolve = undefined;
  },
}));

/** Show the picker; the path chosen, or null when it was closed. */
export function pickOnDevice(request: PickRequest): Promise<string | null> {
  useDevicePicker.getState().answer(null);
  return new Promise((done) => {
    resolve = done;
    useDevicePicker.setState({ request });
  });
}
