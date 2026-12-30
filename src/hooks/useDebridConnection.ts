import { useEffect, useState } from "react";
import { backend } from "@/services/backend";
import { debridError } from "@/services/debrid";
import type { DebridProvider } from "@/types/api";

export type DebridConnection = { provider: DebridProvider } | null;

/** Reading the local connection must work without mounting the account
 * dialog. Undefined means the lookup is in flight, null means disconnected. */
export function useDebridConnection() {
  const [connection, setConnection] = useState<DebridConnection>();
  const [error, setError] = useState("");
  useEffect(() => {
    let active = true;
    backend.debridConnected().then(async (stored) => {
      if (!active) return;
      if (!stored) { setConnection(null); return; }
      let provider: DebridProvider = "off";
      try { provider = await backend.debridProvider(); }
      catch (e) { if (active) setError(debridError(e)); }
      if (active) setConnection({ provider });
    }).catch((e) => {
      if (active) { setConnection(null); setError(debridError(e)); }
    });
    return () => { active = false; };
  }, []);
  return { connection, setConnection, error, setError };
}
