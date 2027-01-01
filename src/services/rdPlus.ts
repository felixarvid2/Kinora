import { t } from "@/i18n";
import type { DebridProvider } from "@/types/api";
import { backend } from "./backend";
import type { AddonStream } from "./openStreams";

// Only send v1 info hashes. A full magnet can include private tracker keys.
export function torrentHash(stream: Pick<AddonStream, "kind" | "url">) {
  if (stream.kind !== "torrent" || !stream.url.startsWith("magnet:?")) return;
  for (const xt of new URLSearchParams(stream.url.slice(8)).getAll("xt")) {
    const value = /^urn:btih:([a-f0-9]{40}|[a-z2-7]{32})$/i.exec(xt)?.[1];
    if (!value) continue;
    if (value.length === 40) return value.toLowerCase();
    // Legacy magnets can encode the same 20 bytes in base32.
    let bits = 0, buffer = 0, hex = "";
    for (const c of value.toUpperCase()) {
      buffer = (buffer << 5) | "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567".indexOf(c);
      bits += 5;
      if (bits >= 8) {
        bits -= 8;
        hex += ((buffer >>> bits) & 255).toString(16).padStart(2, "0");
      }
    }
    return hex;
  }
}

export function providerName(provider: DebridProvider) {
  return provider === "dmm" ? "Debrid Media Manager" : provider === "stremthru" ? "StremThru" : t("Off");
}

export function lookupError(error: unknown, provider: DebridProvider) {
  const name = providerName(provider);
  switch ((error as Error)?.message) {
    case "rd_plus_auth": return provider === "dmm"
      ? t("Check your DMM API key and sponsor subscription.")
      : t("StremThru could not authorize your Real-Debrid account.");
    case "rd_plus_limit": return t("{name} is rate limiting checks. Try again later.", { name });
    case "rd_store": return t("Could not access the device keychain.");
    default: return t("Could not check RD+ with {name}.", { name });
  }
}

export function sourceHashes(streams: AddonStream[]) {
  return [...new Set(streams.map(torrentHash).filter((h): h is string => !!h))].slice(0, 500);
}

// Preserve the order of similar sources within each group. Failure to look
// up availability should never block normal Real-Debrid playback.
export async function preferCached(streams: AddonStream[], signal: AbortSignal) {
  if (streams.length < 2) return streams;
  try {
    const provider = await backend.debridProvider();
    const hashes = sourceHashes(streams);
    if (signal.aborted || provider === "off" || !hashes.length) return streams;
    const hits = new Set(await backend.debridCached(provider, hashes, signal));
    const cached: AddonStream[] = [];
    const others: AddonStream[] = [];
    for (const stream of streams) {
      (hits.has(torrentHash(stream) ?? "") ? cached : others).push(stream);
    }
    return cached.concat(others);
  } catch {
    return streams;
  }
}

// A detail page can receive primary and add-on sources in several waves.
// Scope the short-lived reports to the active connection object. Reconnecting
// or changing provider replaces it, so account changes never reuse reports.
interface Report {
  pending?: AbortSignal;
  expires: number;
  result: Promise<boolean>;
}
const reports = new WeakMap<object, Map<string, Report>>();

export async function availability(connection: { provider: DebridProvider }, hashes: string[], signal?: AbortSignal) {
  signal?.throwIfAborted();
  const { provider } = connection;
  if (provider === "off" || !hashes.length) return new Set<string>();
  let cache = reports.get(connection);
  if (!cache) reports.set(connection, cache = new Map());
  const now = Date.now();
  for (const [hash, entry] of cache) if (entry.expires <= now || entry.pending?.aborted) cache.delete(hash);
  const missing = [...new Set(hashes)].filter((hash) => !cache.has(hash));
  if (missing.length) {
    const lookup = (signal ? backend.debridCached(provider, missing, signal)
      : backend.debridCached(provider, missing)).then((hits) => {
      signal?.throwIfAborted();
      return new Set(hits);
    });
    for (const hash of missing) {
      const entry: Report = {
        pending: signal,
        expires: now + 60_000,
        result: lookup.then((hits) => {
          entry.pending = undefined;
          const hit = hits.has(hash);
          entry.expires = Date.now() + (hit ? 60_000 : 15_000);
          return hit;
        }, (error) => {
          if (cache.get(hash) === entry) cache.delete(hash);
          throw error;
        }),
      };
      cache.set(hash, entry);
    }
  }
  const results = Promise.all(hashes.map((hash) => cache.get(hash)!.result));
  while (cache.size > 1500) cache.delete(cache.keys().next().value!);
  const hits = await results;
  return new Set(hashes.filter((_, i) => hits[i]));
}
