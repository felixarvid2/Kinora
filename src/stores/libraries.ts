import { create } from "zustand";
import type { Library, LibraryKind } from "@/types/api";
import { backend } from "@/services/backend";
import { toast } from "./toasts";

interface LibraryStore {
  libraries: Library[];
  loaded: boolean;
  refresh: () => Promise<void>;
  create: (name: string, kind: LibraryKind) => Promise<Library | null>;
  rename: (id: number, name: string) => Promise<void>;
  remove: (id: number) => Promise<void>;
  addFolder: (libraryId: number, path: string) => Promise<void>;
  removeFolder: (folderId: number) => Promise<void>;
}

async function attempt<T>(fn: () => Promise<T>): Promise<T | null> {
  try {
    return await fn();
  } catch (e) {
    toast.error((e as Error).message);
    return null;
  }
}

export const useLibraries = create<LibraryStore>((set, get) => ({
  libraries: [],
  loaded: false,
  refresh: async () => {
    const libraries = await attempt(backend.listLibraries);
    if (libraries) set({ libraries, loaded: true });
  },
  create: async (name, kind) => {
    const lib = await attempt(() => backend.createLibrary(name, kind));
    await get().refresh();
    return lib;
  },
  rename: async (id, name) => {
    await attempt(() => backend.renameLibrary(id, name));
    await get().refresh();
  },
  remove: async (id) => {
    await attempt(() => backend.deleteLibrary(id));
    await get().refresh();
  },
  addFolder: async (libraryId, path) => {
    await attempt(() => backend.addLibraryFolder(libraryId, path));
    await get().refresh();
  },
  removeFolder: async (folderId) => {
    await attempt(() => backend.removeLibraryFolder(folderId));
    await get().refresh();
  },
}));
