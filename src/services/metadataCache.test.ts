import { expect, it, vi } from "vitest";
import { MetadataCache } from "./metadataCache";

it("keeps the most recently viewed pages within both limits", () => {
  const cache = new MetadataCache<number>(2, 10, 1000);
  cache.put("x", 1, 2);
  cache.put("y", 2, 2);
  expect(cache.get("x")).toBe(1);
  cache.put("z", 3, 2);
  expect(cache.get("y")).toBeUndefined();
  cache.put("x", 4, 8);
  expect(cache.get("z")).toBeUndefined();
  expect(cache.get("x")).toBe(4);
  cache.put("x", 5, 10);
  expect(cache.get("x")).toBeUndefined();
});

it("expires even frequently viewed pages and frees their space", () => {
  const clock = vi.spyOn(Date, "now").mockReturnValue(0);
  try {
    const cache = new MetadataCache<number>(2, 6, 1000);
    cache.put("x", 1, 2);
    clock.mockReturnValue(500);
    cache.put("y", 2, 2);
    expect(cache.get("x")).toBe(1);
    clock.mockReturnValue(1000);
    cache.put("z", 3, 2);
    expect(cache.get("x")).toBeUndefined();
    expect(cache.get("y")).toBe(2);
  } finally { clock.mockRestore(); }
});
