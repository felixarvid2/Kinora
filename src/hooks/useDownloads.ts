import { useEffect } from "react";
import { backend } from "@/services/backend";
import { useLoad } from "./useLoad";

export function useDownloads() {
  const result = useLoad(backend.downloads, []);
  const { data: downloads, error, reload: load } = result;
  useEffect(() => {
    const refresh = () => void load();
    window.addEventListener("kinora:travel-updated", refresh);
    return () => window.removeEventListener("kinora:travel-updated", refresh);
  }, [load]);
  // Refresh while something is downloading.
  const active = !error && (downloads ?? []).some((d) => d.status === "downloading" || d.status === "queued");
  useEffect(() => {
    if (!active) return;
    const timer = setInterval(() => void load(), 1000);
    return () => clearInterval(timer);
  }, [active, load]);

  return result;
}
