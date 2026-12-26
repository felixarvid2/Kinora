import { profileKey } from "@/lib/profile";
import { chromecastSupport, type AddonStream } from "./openStreams";

const key = profileKey("kinora.streams.order");
export type SourceOrder = "default" | "cached" | "cast" | "size" | "https";

export function savedOrder(): SourceOrder {
  try {
    const order = localStorage.getItem(key);
    if (order === "cached" || order === "size" || order === "cast" || order === "https") return order;
  } catch { /* Use the provider's ranking. */ }
  return "default";
}

export function saveOrder(order: SourceOrder) {
  try { localStorage.setItem(key, order); } catch { /* Keep it for this view. */ }
}

// Calculate compatibility and cache keys once per item. A tie keeps the
// provider's ranking. Never rearrange the provider's cached array in place.
export function orderedSources(sources: AddonStream[], order: SourceOrder, cached: (s: AddonStream) => boolean) {
  if (order === "default") return sources.slice();
  function rank(source: AddonStream) {
    switch (order) {
      case "size": return source.size && source.size > 0 ? source.size : Infinity;
      case "cached": return cached(source) ? 0 : 1;
      case "cast": return { likely: 0, unknown: 1, unsupported: 2 }[chromecastSupport(source)];
      case "https": return source.kind === "direct" ? 0 : 1;
      default: return 0;
    }
  }
  return sources.map((source) => ({ source, rank: rank(source) }))
    .sort((a, b) => a.rank - b.rank).map(({ source }) => source);
}
