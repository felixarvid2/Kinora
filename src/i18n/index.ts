// Interface translations. The English text is the key: `t("Play")` shows
// "Spela upp" in Swedish and "Play" in English, and a string without a
// translation falls back to English. `src/i18n/i18n.test.ts` checks that
// every string the code passes to `t`, `tn` or `msg` has a Swedish
// translation with the same placeholders.

import type { UiLanguage } from "@/types/api";

let current: UiLanguage = "en";

const dictionaries: Record<UiLanguage, Record<string, string>> = { en: {}, sv: {} };

// Keep the full dictionary out of the initial script. The language changes
// only after its local chunk is ready, so a page never mixes two languages.
export async function prepareLanguage(language: UiLanguage) {
  if (language === "sv") dictionaries.sv = (await import("./sv")).sv;
}

export function setLanguage(language: UiLanguage) {
  current = dictionaries[language] ? language : "en";
  if (typeof document !== "undefined") document.documentElement.lang = current;
}

export function language(): UiLanguage {
  return current;
}

/** Translate an English interface string. `{name}` is filled from `vars`. */
export function t(text: string, vars?: Record<string, string | number>): string {
  const template = dictionaries[current][text] ?? text;
  if (!vars) return template;
  return template.replace(/\{(\w+)\}/g, (whole, key: string) => (key in vars ? String(vars[key]) : whole));
}

/** `t` with one form for exactly one and another for the rest; `{n}` is the count. */
export function tn(n: number, one: string, other: string, vars?: Record<string, string | number>): string {
  return t(n === 1 ? one : other, { n, ...vars });
}

/**
 * Marks a string for translation without translating it yet, for constants
 * defined at module level: translate it where it is shown, with `t(value)`.
 */
export function msg(text: string): string {
  return text;
}

/** The locale for dates and numbers. */
export function locale(): string {
  return current === "sv" ? "sv-SE" : "en-GB";
}
