import { create } from "zustand";
import { homeLayout } from "@/services/homeLayout";
import { enableSuggestions } from "@/services/localSuggestions";
import type { AppSettings } from "@/types/api";
import { languages, saveProfile } from "@/services/profileQueue";
import { backend } from "@/services/backend";
import { toast } from "./toasts";
import { prepareLanguage, t } from "@/i18n";

export const TV_POSTER = { small: 178, medium: 208, large: 242 };

interface SettingsStore {
  settings: AppSettings | null;
  /** Why the settings could not be loaded. */
  error: Error | null;
  load: () => Promise<void>;
  /** Apply a change to a copy of the settings and save it. */
  update: (change: (draft: AppSettings) => void) => Promise<boolean>;
}

export const useSettings = create<SettingsStore>((set, get) => ({
  settings: null,
  error: null,
  load: async () => {
    try {
      const settings = await backend.getSettings();
      await prepareLanguage(settings.interface.language);
      set({ settings, error: null });
      applyInterface(settings);
    } catch (e) {
      set({ error: e as Error });
      toast.error(t("Settings could not be loaded: {message}", { message: (e as Error).message }));
    }
  },
  update: async (change) => {
    const current = get().settings;
    if (!current) return false;
    const draft = structuredClone(current);
    change(draft);
    try {
      if (current.interface.language !== draft.interface.language) await prepareLanguage(draft.interface.language);
      const saved = await backend.saveSettings(draft);
      set({ settings: saved });
      applyInterface(saved);
      const preferences = languages(saved);
      if (JSON.stringify(preferences) !== JSON.stringify(languages(current))) {
        await saveProfile([preferences]).catch(() => {});
      }
      return true;
    } catch (e) {
      toast.error((e as Error).message);
      return false;
    }
  },
}));

/** Reflect interface settings on the document root. */
export function applyInterface(settings: AppSettings) {
  enableSuggestions(homeLayout(settings.interface).visible.has("recommendations"));
  const root = document.documentElement;
  const theme = settings.interface.theme;
  const light = theme === "light" || (theme === "system" && window.matchMedia?.("(prefers-color-scheme: light)").matches);
  root.classList.toggle("light", !!light);
  root.classList.toggle("dark", !light);
  root.classList.toggle("reduce-motion", settings.interface.reduce_motion);
  root.style.setProperty("--tv-poster", TV_POSTER[settings.interface.poster_size] + "px");
}
