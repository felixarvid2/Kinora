import { useEffect, useMemo, useState } from "react";
import type { StremioAddon } from "@/types/api";
import type { AddonStream } from "@/services/openStreams";
import { addonError, addonSources } from "@/services/stremio";

interface Results {
  pending: number;
  streams: AddonStream[];
  errors: string[];
}

// Each add-on settles independently. Keep the primary catalogue available
// while a slow provider responds, and discard results from previous episodes.
export function useStremioSources(addons: StremioAddon[], kind: string, video: string | undefined, run: number) {
  const request = useMemo(() => ({ video, addons: addons.filter((a) => a.types.includes(kind)), run }), [video, addons, kind, run]);
  const [results, setResults] = useState<Results & { request: typeof request }>();
  useEffect(() => {
    if (!request.video || !request.addons.length) return;
    const controller = new AbortController();
    const initial = { request, pending: request.addons.length, streams: [], errors: [] };
    setResults(initial);
    for (const addon of request.addons) {
      const receive = (streams: AddonStream[], error?: string) => {
        if (controller.signal.aborted) return;
        setResults((old) => old?.request !== request ? old : {
          request, pending: old.pending - 1, streams: [...old.streams, ...streams],
          errors: error ? [...old.errors, addon.name + " · " + error] : old.errors,
        });
      };
      addonSources(addon, request.video, request.run > 0, controller.signal).then((streams) => receive(streams), (e) => receive([], addonError(e)));
    }
    return () => controller.abort();
  }, [request]);
  const update = (source: AddonStream, replacement: AddonStream) => {
    setResults((old) => old && { ...old, streams: old.streams.map((s) => s === source ? replacement : s) });
  };
  return { update, supported: request.addons.length > 0, data: results?.request === request ? results : undefined };
}
