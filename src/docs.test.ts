// The user guide keeps up with the app, and the Swedish one with the English.

import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { SETTINGS_TABS } from "@/pages/Settings";
import { sv } from "@/i18n/sv";

const read = (name: string) => readFileSync(join(__dirname, "../docs", name), "utf8").replace(/\r\n/g, "\n");
const en = read("USER_GUIDE.md");
const swedish = read("USER_GUIDE.sv.md");

const withoutCode = (guide: string) => guide.replace(/^```[\s\S]*?^```$/gm, "");
const headings = (guide: string) => [...withoutCode(guide).matchAll(/^(#+) (.+)$/gm)].map((m) => ({ level: m[1]!.length, text: m[2]! }));

/** The third-level headings under a second-level one. */
function sections(guide: string, under: string): string[] {
  const all = headings(guide);
  const start = all.findIndex((h) => h.level === 2 && h.text === under);
  expect(start, `the guide has the heading ${under}`).toBeGreaterThanOrEqual(0);
  const rest = all.slice(start + 1);
  const end = rest.findIndex((h) => h.level <= 2);
  return rest.slice(0, end < 0 ? undefined : end).map((h) => h.text);
}

/** `#anchor` as GitHub makes it from a heading. */
const anchor = (text: string) => text.toLowerCase().replace(/[^\p{L}\p{N}\s-]/gu, "").replace(/ /g, "-");

describe("the user guide", () => {
  it("has a section for each settings tab, in the order of the tabs", () => {
    expect(sections(en, "Settings")).toEqual(SETTINGS_TABS.map((tab) => tab.label));
    expect(sections(swedish, sv["Settings"]!)).toEqual(SETTINGS_TABS.map((tab) => sv[tab.label]));
  });

  it("has the same shape in Swedish", () => {
    // One line for each heading, list entry, table row, code block and picture.
    const shape = (guide: string) =>
      [...withoutCode(guide).matchAll(/^(#+ |- |\d\. |\||!\[)/gm)].map((m) => m[1]!.trim());
    const outline = (guide: string) => headings(guide).map((h) => h.level);
    expect(outline(swedish)).toEqual(outline(en));
    expect(shape(swedish)).toEqual(shape(en));
    const pictures = (guide: string) => [...guide.matchAll(/!\[[^\]]+\]\((.+?)\)/g)].map((m) => m[1]);
    expect(pictures(swedish)).toEqual(pictures(en));
  });

  it("names the same commands, files and options in Swedish", () => {
    const code = (guide: string) => new Set([...withoutCode(guide).matchAll(/`([^`]+)`/g)].map((m) => m[1]!.replace(/\s+/g, " ")));
    // Example names that are translated.
    const examples = /Film Title|path\/to|Show\/|<file>|Track\.flac/;
    const missing = [...code(en)].filter((c) => !examples.test(c) && !code(swedish).has(c));
    expect(missing).toEqual([]);
  });

  it("uses the words of the Swedish interface for its buttons and menus", () => {
    const plain = swedish.replace(/\s+/g, " ").toLowerCase();
    const names = [...en.replace(/\n\s*/g, " ").matchAll(/\*\*(.+?)\*\*/g)].flatMap((m) => m[1]!.split(" → ")).map((n) => n.replace(/[:.]$/, ""));
    const known = [...new Set(names)].filter((n) => sv[n]);
    expect(known.length).toBeGreaterThan(40);
    expect(known.filter((n) => !plain.includes(sv[n]!.toLowerCase())).map((n) => `${n} → ${sv[n]}`)).toEqual([]);
  });

  it("links to headings that exist, and to the other language", () => {
    for (const guide of [en, swedish]) {
      const anchors = headings(guide).map((h) => anchor(h.text));
      for (const [, target] of guide.matchAll(/\]\(#([^)]+)\)/g)) expect(anchors).toContain(target);
    }
    expect(en.slice(0, 200)).toContain("(USER_GUIDE.sv.md)");
    expect(swedish.slice(0, 200)).toContain("(USER_GUIDE.md)");
  });
});
