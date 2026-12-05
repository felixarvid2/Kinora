/** `3725.4` → `1:02:05`; `65` → `1:05`. Negative and invalid input give `0:00`. */
export function formatTime(seconds: number | null | undefined): string {
  if (seconds == null || !Number.isFinite(seconds) || seconds < 0) return "0:00";
  const total = Math.floor(seconds);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const ss = String(s).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

/** File name without directories or extension; URLs keep their last segment. */
export function displayName(location: string): string {
  const clean = location.split(/[?#]/)[0] ?? location;
  const last = clean.split(/[\\/]/).filter(Boolean).pop() ?? location;
  let decoded = last;
  try {
    decoded = decodeURIComponent(last);
  } catch {
    /* keep the raw segment */
  }
  return decoded.replace(/\.[a-z0-9]{2,4}$/i, "") || location;
}

/** Track label such as `English · Surround 5.1 · EAC3 5.1`. */
export function trackLabel(t: {
  title: string | null;
  language: string | null;
  codec: string | null;
  channels: number | null;
  external: boolean;
  forced: boolean;
}): string {
  const parts: string[] = [];
  if (t.language) parts.push(languageName(t.language));
  if (t.title && t.title !== t.language) parts.push(t.title);
  const tech = [t.codec?.toUpperCase(), channelLabel(t.channels)].filter(Boolean).join(" ");
  if (tech) parts.push(tech);
  if (t.forced) parts.push("Forced");
  if (t.external) parts.push("External");
  return parts.join(" · ") || "Unknown";
}

function channelLabel(channels: number | null): string | null {
  if (!channels) return null;
  return ({ 1: "Mono", 2: "Stereo", 6: "5.1", 8: "7.1" } as Record<number, string>)[channels] ?? `${channels}ch`;
}

const LANGUAGES: Record<string, string> = {
  en: "English", eng: "English", sv: "Swedish", swe: "Swedish", de: "German", ger: "German", deu: "German",
  fr: "French", fre: "French", fra: "French", es: "Spanish", spa: "Spanish", it: "Italian", ita: "Italian",
  ja: "Japanese", jpn: "Japanese", ko: "Korean", kor: "Korean", zh: "Chinese", chi: "Chinese", zho: "Chinese",
  no: "Norwegian", nor: "Norwegian", nb: "Norwegian", da: "Danish", dan: "Danish", fi: "Finnish", fin: "Finnish",
  nl: "Dutch", dut: "Dutch", nld: "Dutch", pt: "Portuguese", por: "Portuguese", ru: "Russian", rus: "Russian",
  pl: "Polish", pol: "Polish", ar: "Arabic", ara: "Arabic", hi: "Hindi", hin: "Hindi", tr: "Turkish", tur: "Turkish",
};

export function languageName(code: string): string {
  return LANGUAGES[code.toLowerCase()] ?? code.toUpperCase();
}

/** `1700000000` → a short relative description such as `3 days ago`. */
export function relativeTime(unixSeconds: number, now = Date.now() / 1000): string {
  const diff = Math.max(0, now - unixSeconds);
  if (diff < 60) return "just now";
  const units: [number, string][] = [
    [60 * 60 * 24 * 365, "year"],
    [60 * 60 * 24 * 30, "month"],
    [60 * 60 * 24 * 7, "week"],
    [60 * 60 * 24, "day"],
    [60 * 60, "hour"],
    [60, "minute"],
  ];
  for (const [size, name] of units) {
    if (diff >= size) {
      const n = Math.floor(diff / size);
      return `${n} ${name}${n === 1 ? "" : "s"} ago`;
    }
  }
  return "just now";
}
