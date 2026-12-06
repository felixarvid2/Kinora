import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { language, setLanguage, t, tn } from "./index";
import { sv } from "./sv";

/** Every source file of the interface, except tests and the translations. */
function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return name === "i18n" ? [] : sources(path);
    return /\.tsx?$/.test(name) && !/\.test\.tsx?$/.test(name) ? [path] : [];
  });
}

/** String literals passed to t(), tn() and msg(). */
function marked(code: string): string[] {
  const out: string[] = [];
  const literal = String.raw`"((?:[^"\\]|\\.)*)"`;
  const patterns = [
    new RegExp(String.raw`\b(?:t|msg)\(\s*${literal}`, "g"),
    new RegExp(String.raw`\btn\([^,]+,\s*${literal}\s*,\s*${literal}`, "g"),
  ];
  for (const re of patterns) {
    for (const m of code.matchAll(re)) {
      for (const s of m.slice(1)) if (s !== undefined) out.push(JSON.parse(`"${s}"`) as string);
    }
  }
  return out;
}

const placeholders = (s: string) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();

describe("translations", () => {
  afterEach(() => setLanguage("en"));

  it("translate, fill placeholders and fall back to English", () => {
    expect(t("Play")).toBe("Play");
    setLanguage("sv");
    expect(language()).toBe("sv");
    expect(t("Play")).toBe(sv["Play"]);
    expect(t("A string nobody translated")).toBe("A string nobody translated");
    expect(tn(1, "{n} item", "{n} items")).toBe(sv["{n} item"]!.replace("{n}", "1"));
    expect(tn(3, "{n} item", "{n} items")).toBe(sv["{n} items"]!.replace("{n}", "3"));
  });

  it("cover every string in the interface, with the same placeholders", () => {
    const root = join(__dirname, "..");
    const missing: string[] = [];
    const mismatched: string[] = [];
    let count = 0;
    for (const file of sources(root)) {
      for (const s of marked(readFileSync(file, "utf8"))) {
        count++;
        const translated = sv[s];
        if (translated === undefined) missing.push(`${file.slice(root.length + 1)}: ${s}`);
        else if (placeholders(translated).join() !== placeholders(s).join()) mismatched.push(`${s} → ${translated}`);
      }
    }
    expect(count).toBeGreaterThan(0);
    expect(missing).toEqual([]);
    expect(mismatched).toEqual([]);
  });

  it("have no empty translations", () => {
    expect(Object.entries(sv).filter(([, v]) => !v.trim())).toEqual([]);
  });
});
