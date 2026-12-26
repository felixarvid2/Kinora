import { beforeEach, expect, it } from "vitest";
import { orderedSources, savedOrder, saveOrder } from "./sourceOrder";
import type { AddonStream } from "./openStreams";

beforeEach(() => localStorage.clear());

it("keeps all sources, leaves ties stable and sorts unknown sizes last", () => {
  const sources = [
    { filename: "A", kind: "torrent" }, { filename: "B", kind: "torrent", size: 2 },
    { filename: "C", kind: "direct", size: 1 }, { filename: "D", kind: "direct", size: 2 },
  ] as AddonStream[];
  const cached = (s: AddonStream) => s.filename === "B";
  expect(savedOrder()).toBe("default");
  saveOrder("size");
  expect(orderedSources(sources, savedOrder(), cached).map((s) => s.filename)).toEqual(["C", "B", "D", "A"]);
  expect(orderedSources(sources, "cached", cached)[0]?.filename).toBe("B");
  expect(orderedSources(sources, "https", cached)[0]?.filename).toBe("C");
  expect(sources[0]?.filename).toBe("A");
});
