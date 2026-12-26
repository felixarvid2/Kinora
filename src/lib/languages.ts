import { language, locale, t } from "@/i18n";
import catalogue from "../../crates/kinora-playback/src/subtitle_languages.json";

// Bundle both translations. Some Android WebViews have only a subset of the
// CLDR language names. The first code in each group is the picker value.
const normalise = (tag: string) => tag.trim().replaceAll("_", "-").toLowerCase();
const byCode = new Map(catalogue.flatMap((entry) =>
  entry.codes.map((code) => [normalise(code), entry] as const)));

export const languageChoices = catalogue.map(({ codes }) => codes[0]!);

export function languageKey(tag: string): string {
  const key = normalise(tag);
  return byCode.get(key)?.codes[0] ?? key;
}

/** Preserve the first saved spelling and preference order when aliases overlap. */
export function uniqueLanguages(tags: string[]): string[] {
  const seen = new Set<string>();
  return tags.filter((tag) => {
    const key = languageKey(tag);
    if (!key || seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

export function languageName(tag: string): string {
  const key = normalise(tag);
  const known = byCode.get(key);
  if (known) return known[language()];
  // Retain names for additional regional tags and languages from older settings.
  try {
    const name = new Intl.DisplayNames(locale(), { type: "language", fallback: "none" }).of(key);
    if (name && normalise(name) !== key) return name;
  } catch {
    // Invalid metadata or a WebView without DisplayNames.
  }
  return byCode.get(key.split("-")[0]!)?.[language()] ?? t("Unknown language");
}

export function languageFromTitle(title: string): string | null {
  const token = /^[\p{L}]+/u.exec(title)?.[0].toLowerCase();
  if (!token) return null;
  const match = byCode.get(normalise(title)) ?? byCode.get(token) ?? catalogue.find(({ en, sv }) => en.toLowerCase() === token || sv === token);
  return match?.[language()] ?? null;
}

/** Open Streams labels often repeat the language as in "swe · Film.srt". */
export function withoutLanguagePrefix(title: string, tag: string): string {
  const [prefix, ...rest] = title.split(" · ");
  if (!prefix || languageKey(prefix) !== languageKey(tag)) return title;
  return rest.join(" · ");
}
