import { t } from "@/i18n";
import { profileKey } from "@/lib/profile";

export type Delivery = "direct" | "remux" | "encode" | "server";
export type CastQuality = "auto" | "original" | "1080p" | "720p";
export type ConfirmedRoute = [string, Delivery, CastQuality];

export function deliveryLabel(route: Delivery, server = false) {
  switch (route) {
    case "direct": return t("Direct playback from this device");
    case "remux": return server ? t("Server repackages the original video") : t("This device repackages the original video");
    case "encode": return server ? t("Server converts the video") : t("This device converts the video");
    case "server": return t("Adaptive video from Kinora Server");
  }
}

// Local to this viewer. No titles, server logins, transfer permissions
// or media URLs. An explicit selection always wins over a remembered one.
const key = profileKey("kinora.cast.receivers");
type Profile = { receiver: string; quality: CastQuality };

// The native session reports its IP. Use the ID from the selected mDNS
// entry to associate subsequent quality changes even after the dialog closes.
let selected: { address: string; id?: string } | undefined;
export function selectReceiver({ address, id }: { address: string; id?: string }) {
  selected = { address, id };
}

export function preferenceId({ address, id }: { address: string; id?: string }) {
  return id && /^[0-9a-f]{32}$/.test(id) ? id : address;
}
export function castProfiles(): Profile[] {
  try {
    const data: Profile[] = JSON.parse(localStorage.getItem(key) ?? "[]");
    return data.filter(p => typeof p?.receiver === "string" &&
      ["auto", "original", "1080p", "720p"].includes(p.quality)).slice(0, 24);
  } catch { return []; }
}

export function recordRoute([address, route, quality]: ConfirmedRoute) {
  // A grant belongs to one source and may require new consent next time.
  if (route === "server") return;
  const receiver = preferenceId(selected?.address === address ? selected : { address });
  const profiles = castProfiles().filter(p => p.receiver !== receiver);
  profiles.unshift({ receiver, quality });
  try { localStorage.setItem(key, JSON.stringify(profiles.slice(0, 24))); } catch { /* Optional. */ }
}

export function resetRoutes() {
  try { localStorage.removeItem(key); } catch { /* Optional. */ }
}
