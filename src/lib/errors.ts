// Messages the backend writes in English that the interface shows in its own
// language. `src/components/Lists.test.tsx` reads the Rust source, so a rule
// check added there without a translation here fails.

import { msg, t } from "@/i18n";

const RULE_ERRORS = [
  msg("the rules of a smart list are not readable"),
  msg("unknown rule: {name}"),
  msg("a smart list needs at least one rule"),
  msg("unknown kind of item: {kind}"),
  msg("years in a rule must be between {from} and {to}"),
  msg("the first year is after the last year"),
  msg("the limit must be between 1 and {max}"),
];

/** A backend error as a sentence in the interface language, when it is known. */
export function explain(message: string): string {
  const text = message.replace(/^invalid data: /, "");
  for (const template of RULE_ERRORS) {
    const names: string[] = [];
    const pattern = template.replace(/\{(\w+)\}/g, (_, name: string) => {
      names.push(name);
      return "(.+)";
    });
    const found = new RegExp(`^${pattern}$`).exec(text);
    if (!found) continue;
    const s = t(template, Object.fromEntries(names.map((n, i) => [n, found[i + 1]!])));
    return `${s[0]!.toUpperCase()}${s.slice(1)}.`;
  }
  return text;
}
