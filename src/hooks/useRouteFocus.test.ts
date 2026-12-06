import { describe, expect, it } from "vitest";
import { isNewPage, pageKey, pageTitle } from "./useRouteFocus";

describe("isNewPage", () => {
  it("counts a move to another page", () => {
    expect(isNewPage("/", "/movies")).toBe(true);
    expect(isNewPage("/item/1", "/item/2")).toBe(true);
    expect(isNewPage("/settings", "/plugins")).toBe(true);
  });
  it("does not count the same page or a settings section", () => {
    expect(isNewPage("/search", "/search")).toBe(false);
    expect(isNewPage("/settings", "/settings/playback")).toBe(false);
    expect(isNewPage("/settings/playback", "/settings/about")).toBe(false);
  });
});

describe("pageTitle", () => {
  it("names the page before the application", () => {
    expect(pageTitle("Movies")).toBe("Movies – Kinora");
    expect(pageTitle("  ")).toBe("Kinora");
    expect(pageTitle(null)).toBe("Kinora");
  });
});

describe("pageKey", () => {
  it("is one key for all settings sections", () => {
    expect(pageKey("/settings")).toBe("/settings");
    expect(pageKey("/settings/playback")).toBe("/settings");
    expect(pageKey("/settingsx")).toBe("/settingsx");
    expect(pageKey("/item/3")).toBe("/item/3");
  });
});
