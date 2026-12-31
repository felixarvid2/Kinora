import { useEffect } from "react";
import { create } from "zustand";
import { backend } from "@/services/backend";
import { t } from "@/i18n";
import { toast } from "@/stores/toasts";

// Only the local ID survives the pairing dialog. The credential never
// reaches storage, a settings backup or profile synchronisation.
export const useConnectedPhone = create<{ id: string | null }>(() => ({ id: null }));

export async function disconnectPhone(id: string) {
  try {
    await backend.tvDisconnectPhone(id);
    if (useConnectedPhone.getState().id === id) useConnectedPhone.setState({ id: null });
  } catch {
    toast.error(t("Could not disconnect the phone. Leave Kinora on the TV to end the session."));
  }
}

export function usePhoneSession() {
  const id = useConnectedPhone(state => state.id);
  useEffect(() => {
    // Drop an orphaned session after a full WebView reload.
    if (!useConnectedPhone.getState().id) void backend.tvDisconnectPhone(null).catch(() => {});
    return () => {
      const current = useConnectedPhone.getState().id;
      if (current) void disconnectPhone(current);
    };
  }, []);
  useEffect(() => {
    if (!id) return;
    let live = true;
    const timer = setInterval(async () => {
      const status = await backend.tvPhoneStatus(id).catch(() => null);
      if (!live || useConnectedPhone.getState().id !== id) return;
      if (status?.state === "closed") useConnectedPhone.setState({ id: null });
    }, 3500);
    return () => { live = false; clearInterval(timer); };
  }, [id]);
}
