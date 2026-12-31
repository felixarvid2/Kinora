import { t } from "@/i18n";
import { useSettings } from "@/stores/settings";
import type { AppSettings } from "@/types/api";
import { Select } from "./ui";

export function AudioMode() {
  const mode = useSettings(s => s.settings?.playback.audio_mode);
  const update = useSettings(s => s.update);
  return <Select<AppSettings["playback"]["audio_mode"]> label={t("Listening mode")}
    value={mode ?? "original"} onChange={value => void update(s => { s.playback.audio_mode = value; })}
    options={[
      { value: "original", label: t("Original sound") },
      { value: "dialogue", label: t("Clear dialogue") },
      { value: "night", label: t("Night mode") },
    ]} />;
}
