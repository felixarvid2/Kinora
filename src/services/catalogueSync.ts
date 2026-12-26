import { useEffect } from "react";
import { backend, inTauri } from "./backend";
import { useScans } from "@/stores/scans";
import { profileKey } from "@/lib/profile";
import type { RemoteServer } from "@/types/api";

const key = profileKey("kinora.catalogueSync");
function identity(s: RemoteServer) {
  return JSON.stringify([s.id, s.url, s.username, s.createdAt]);
}
export function enabledFor(s: RemoteServer) {
  return localStorage.getItem(key) === identity(s);
}
export function chooseSync(s: RemoteServer, enabled: boolean) {
  if (enabled) localStorage.setItem(key, identity(s));
  else localStorage.removeItem(key);
}

let running = false;
export async function syncNow() {
  if (running || !localStorage.getItem(key)) return;
  running = true;
  try {
    const server = (await backend.remoteServers()).find(enabledFor);
    if (server) {
      const changes = await backend.syncCatalogue(server.id);
      if (changes) useScans.setState(s => ({revision: s.revision + 1}));
      return changes;
    }
  } finally { running = false; }
}

export function useCatalogueSync() {
  useEffect(() => {
    if (!inTauri()) return;
    const run = () => { void syncNow().catch(() => { /* retry on the next interval */ }); };
    run();
    const timer = setInterval(run, 60000);
    window.addEventListener("online", run);
    window.addEventListener("focus", run);
    return () => {
      clearInterval(timer);
      window.removeEventListener("online", run);
      window.removeEventListener("focus", run);
    };
  }, []);
}
