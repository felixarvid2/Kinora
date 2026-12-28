import { act, renderHook } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { backend } from "@/services/backend";
import { useStremioSources } from "./useStremioSources";

it("renders the fast RD+ result independently and cancels outstanding providers on episode change", async () => {
  const fast = { id: "fast", name: "Fast", host: "test.example", types: ["series"], torrentio: false };
  const slow = { ...fast, id: "slow" };
  const hit = { key: "chosen", hash: null, fileIdx: null, title: "", name: "[RD+]", filename: "Sample.S01E02.mkv", size: 123000000, cached: true };
  const signals: AbortSignal[] = [];
  const lookup = vi.spyOn(backend, "stremioStreams").mockImplementation(async (id, video, _, signal) => {
    if (id === "slow") {
      signals.push(signal!);
      return new Promise((resolve) => signal!.addEventListener("abort", () => resolve([hit]), { once: true }));
    }
    return video.endsWith(":2") ? [hit] : [];
  });
  const run = async (addons: typeof fast[]) => {
    const start = performance.now();
    const hook = renderHook((video) => useStremioSources(addons, "series", video, 0), { initialProps: "tt1234567:1:2" });
    await act(async () => {});
    expect(hook.result.current.data?.streams[0]?.stremio?.key).toBe("chosen");
    return { hook, elapsed: performance.now() - start };
  };
  try {
    const baseline = await run([fast]);
    baseline.hook.unmount();
    const { hook, elapsed } = await run([slow, fast]);
    expect(elapsed - baseline.elapsed).toBeLessThan(500);
    expect(hook.result.current.data?.pending).toBe(1);
    await act(async () => hook.rerender("tt1234567:1:3"));
    expect(signals[0]?.aborted).toBe(true);
    expect(hook.result.current.data?.streams).toEqual([]);
    hook.unmount();
    expect(signals[1]?.aborted).toBe(true);
  } finally { lookup.mockRestore(); }
});
