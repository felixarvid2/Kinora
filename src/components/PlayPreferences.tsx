import { useState } from "react";
import { t } from "@/i18n";
import { playPreferences, savePlayPreferences, type PlayPreferences } from "@/services/playPreferences";
import { toast } from "@/stores/toasts";
import { Field, Select, Toggle } from "./ui";

export function PlayPreferencesPanel() {
  const [prefs, setPrefs] = useState(playPreferences);
  const update = (patch: Partial<PlayPreferences>) => {
    const next = { ...prefs, ...patch };
    if (savePlayPreferences(next)) setPrefs(next);
    else toast.error(t("Could not save playback preferences on this device."));
  };
  return <>
    <p className="mb-2 text-sm leading-relaxed text-muted">
      {t("Play now and Resume use these preferences for this profile on this device. Choose source always lets you pick a different file.")}
    </p>
    <Field label={t("Source preference")} description={t("Reported RD+ results are checked on open. Automatic playback never starts a torrent or adds a new cloud transfer.")}>
      <Select<PlayPreferences["delivery"]> label={t("Source preference")} value={prefs.delivery}
        onChange={delivery => update({ delivery })} options={[
          { value: "cloud", label: t("Prefer RD+") }, { value: "direct", label: t("Prefer HTTPS") },
          { value: "cloudOnly", label: t("RD+ only") },
        ]} />
    </Field>
    <Field label={t("Preferred resolution")}>
      <Select<PlayPreferences["resolution"]> label={t("Preferred resolution")} value={prefs.resolution}
        onChange={resolution => update({ resolution })} options={[
          { value: "auto", label: t("Automatic") }, { value: "720", label: "720p" },
          { value: "1080", label: "1080p" }, { value: "2160", label: "4K" },
        ]} />
    </Field>
    <Field label={t("Maximum reported file size")} description={t("A limit also excludes files with an unknown size from automatic selection.")}>
      <Select<PlayPreferences["maxGiB"]> label={t("Maximum reported file size")} value={prefs.maxGiB}
        onChange={maxGiB => update({ maxGiB })} options={[
          { value: "any", label: t("No limit") },
          ...(["1", "2", "5", "10", "20", "50"] as const).map(value => ({ value, label: value + " GiB" })),
        ]} />
    </Field>
    <Field label={t("Preferred video format")} description={t("Format hints come from providers and filenames. The actual tracks may differ.")}>
      <Select<PlayPreferences["display"]> label={t("Preferred video format")} value={prefs.display}
        onChange={display => update({ display })} options={[
          { value: "auto", label: t("Automatic") }, { value: "sdr", label: "SDR" },
          { value: "hdr", label: "HDR" }, { value: "vision", label: "Dolby Vision" },
        ]} />
    </Field>
    <Field label={t("Preferred sound")}>
      <Select<PlayPreferences["sound"]> label={t("Preferred sound")} value={prefs.sound}
        onChange={sound => update({ sound })} options={[
          { value: "auto", label: t("Automatic") }, { value: "stereo", label: t("Stereo") },
          { value: "surround", label: t("Surround") },
        ]} />
    </Field>
    <Toggle label={t("Prioritise audio and subtitles")} checked={prefs.languages}
      description={t("Match the last selection for this title, then your preferred audio and subtitle languages.")}
      onChange={languages => update({ languages })} />
    <Toggle label={t("Prefer broad compatibility")} checked={prefs.compatibility}
      description={t("Prefer formats likely to play directly even on older Chromecast devices.")}
      onChange={compatibility => update({ compatibility })} />
    <Toggle label={t("Try another matching source")} checked={prefs.retry}
      description={t("If a link expires, try up to two alternatives for the same episode or film and cut before asking. Manual selections stay manual.")}
      onChange={retry => update({ retry })} />
    <Toggle label={t("Learn from successful starts")} checked={prefs.learn}
      description={t("Use the last 16 playback formats to break ties. Turning this off clears them. No names or links are stored.")}
      onChange={learn => update({ learn })} />
  </>;
}
