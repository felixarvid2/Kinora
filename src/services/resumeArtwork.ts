import { profileKey } from "@/lib/profile";
import { displayName } from "@/lib/format";

interface StreamCard {
  title: string;
  cachedFilename?: string;
  images: string[];
}

const storageKey = profileKey("kinora.resumeArtwork.v1");
const maxCards = 48;
const recent = new Map<string, StreamCard>();

// Playback URLs may contain private tokens. Keep only a digest as the key.
async function keyFor(location: string) {
  const bytes = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(location));
  return Array.from(new Uint8Array(bytes), (b) => b.toString(16).padStart(2, "0")).join("");
}

// Home asks for many cards together. Parse a given storage snapshot once
// and still notice changes made by another window or a cleared WebView.
let parsed: { raw: string; cards: Record<string, StreamCard> } | undefined;

function readCards(): Record<string, StreamCard> {
  try {
    const raw = localStorage.getItem(storageKey) ?? "{}";
    if (parsed?.raw === raw) return parsed.cards;
    const cards = JSON.parse(raw);
    if (cards && typeof cards === "object" && !Array.isArray(cards)) {
      parsed = { raw, cards };
      return cards;
    }
  } catch { /* Storage is optional. */ }
  return {};
}

export function validImage(src: unknown): src is string {
  if (typeof src !== "string" || src.length > 4096) return false;
  try {
    const url = new URL(src);
    return ["https:", "http:"].includes(url.protocol) && !url.username && !url.password;
  } catch {
    return false;
  }
}

export async function rememberArtwork(location: string, title: string, sources: (string | undefined)[], cachedFilename?: string) {
  const card = { title, cachedFilename, images: [...new Set(sources.filter(validImage))] };
  recent.delete(location);
  recent.set(location, card);
  if (recent.size > maxCards) recent.delete(recent.keys().next().value!);
  try {
    const key = await keyFor(location);
    const cards = { ...readCards() };
    delete cards[key];
    cards[key] = card;
    localStorage.setItem(storageKey, JSON.stringify(Object.fromEntries(Object.entries(cards).slice(-maxCards))));
  } catch { /* The in-memory copy still works in restricted webviews. */ }
}

export async function streamCard(location: string): Promise<StreamCard | null> {
  const current = recent.get(location);
  if (current) return current;
  try {
    const key = await keyFor(location);
    const card = readCards()[key];
    if (typeof card?.title === "string" && Array.isArray(card.images)) {
      return {
        title: card.title, images: card.images.filter(validImage),
        cachedFilename: typeof card.cachedFilename === "string" ? card.cachedFilename : undefined,
      };
    }
  } catch { /* No persistent storage. */ }
  return null;
}

// Older Internet Archive download links identify the item directly.
export function archiveArtwork(location: string) {
  const id = /^https:\/\/archive\.org\/download\/([\w.-]+)\//i.exec(location)?.[1];
  return id && id !== "." && id !== ".." ? "https://archive.org/services/img/" + id : undefined;
}

export function resumeTitle(location: string) {
  const name = displayName(location).split(/[\\/]/).at(-1)!;
  const episode = /^(.+?)[ ._-]+(s\d{1,3}e\d{1,4})\b/i.exec(name);
  if (episode) return episode[1]!.replace(/[._]+/g, " ") + " · " + episode[2]!.toUpperCase();
  const movie = /^(.+?)[ ._]+((?:19|20)\d\d)[ ._]+(?:\d{3,4}p|blu-?ray|web|hd(?:tv)?|x26[45])\b/i.exec(name);
  return movie ? movie[1]!.replace(/[._]+/g, " ") + " (" + movie[2] + ")" : name;
}
