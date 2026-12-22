import { useCallback, useEffect, useRef, useState } from "react";

export interface Loaded<T> {
  data: T | null;
  error: Error | null;
  /** Ask again. What was loaded stays on screen until the answer is here. */
  reload: () => Promise<void>;
}

/** The backend says the thing itself is gone, so asking again is no use. */
export const isMissing = (e: Error | null): boolean => e?.name === "not_found";

/**
 * Loads what a page shows, now and whenever `deps` change. A failure is kept
 * for the page to show (see `ErrorState`), never swallowed: an empty page
 * and a page that could not be loaded must not look the same.
 */
export function useLoad<T>(fetch: () => Promise<T>, deps: unknown[]): Loaded<T> {
  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState<Error | null>(null);
  const latest = useRef(0);
  const reload = useCallback(async () => {
    const run = ++latest.current;
    try {
      const value = await fetch();
      if (run !== latest.current) return;
      setData(value);
      setError(null);
    } catch (e) {
      if (run !== latest.current) return;
      setError(e as Error);
      if (isMissing(e as Error)) setData(null);
    }
    // `fetch` is what `deps` say it is.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, deps);
  useEffect(() => {
    void reload();
    return () => void latest.current++;
  }, [reload]);
  return { data, error, reload };
}
