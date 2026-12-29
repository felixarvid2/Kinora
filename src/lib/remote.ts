// The remote control of a television: its four arrows move the focus to what
// lies that way on the screen, and OK presses it. The browser has only Tab.

export type Way = "ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown";
export type RemoteKey = Way | "Enter";

const KEYS: string[] = ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Enter"];
const CHOICES = 'a[href], button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), summary, [role="slider"], [tabindex="0"]';

/** A key means something of its own while something else has the screen (the film). True when it was used. */
type Handler = (key: RemoteKey, repeat: boolean) => boolean;
const handlers: Handler[] = [];

export function onRemote(handler: Handler): () => void {
  handlers.push(handler);
  return () => void handlers.splice(handlers.indexOf(handler), 1);
}

const isWay = (key: string): key is Way => key.startsWith("Arrow");

function onScreen(el: HTMLElement): boolean {
  const r = el.getBoundingClientRect();
  return r.width > 0 && r.height > 0 && getComputedStyle(el).visibility !== "hidden";
}

/** What is open on top of the page: a dialog, a menu, or nothing. */
export function openPanel(): HTMLElement | null {
  return [...document.querySelectorAll<HTMLElement>('dialog[open], [role="dialog"]')].at(-1) ?? null;
}

/** Everything in `root` the focus can go to. */
export function choices(root: ParentNode): HTMLElement[] {
  return [...root.querySelectorAll<HTMLElement>(CHOICES)].filter(
    (el) => el.tabIndex >= 0 && !el.matches("[data-no-remote], a button") && onScreen(el),
  );
}

type Box = Pick<DOMRect, "left" | "right" | "top" | "bottom">;

/**
 * How far `to` is from `from` going one way, or null when it is not that way.
 * What lies straight ahead is nearer than what lies to the side of it.
 */
export function distance(from: Box, to: Box, way: Way): number | null {
  const across = way === "ArrowLeft" || way === "ArrowRight";
  const turn = (b: Box) => (across ? { near: b.left, far: b.right, a: b.top, b: b.bottom } : { near: b.top, far: b.bottom, a: b.left, b: b.right });
  let f = turn(from);
  let t = turn(to);
  if (way === "ArrowLeft" || way === "ArrowUp") {
    f = { ...f, near: -f.far, far: -f.near };
    t = { ...t, near: -t.far, far: -t.near };
  }
  // Its middle is further that way, and it begins where this one has begun already.
  if (t.near + t.far <= f.near + f.far + 2 || t.near <= f.near) return null;
  const ahead = Math.max(0, t.near - f.far);
  const aside = Math.max(0, t.a - f.b, f.a - t.b);
  // What lies to the side has to be past this one, or its middle going up or down.
  if (aside > 0 && t.near < (across ? f.far : (f.near + f.far) / 2)) return null;
  const middle = Math.abs(t.a + t.b - f.a - f.b) / 2;
  return ahead + (aside > 0 ? 1000 + aside * 3 : 0) + middle * 0.1;
}

/** The nearest choice that way. */
export function next(from: Box, among: HTMLElement[], way: Way): HTMLElement | null {
  let best: HTMLElement | null = null;
  let least = Infinity;
  for (const el of among) {
    const d = distance(from, el.getBoundingClientRect(), way);
    if (d !== null && d < least) [best, least] = [el, d];
  }
  return best;
}

export function focusOn(el: HTMLElement) {
  el.focus({ preventScroll: true });
  el.scrollIntoView?.({ block: "center", inline: "nearest" });
}

/**
 * Where to begin in a page or a panel: the choice that is made, the first film
 * of a list, what a page is for (Play), else the first there is. Not a text
 * field: a television would open its keyboard for it.
 */
export function begin(root: ParentNode, list = false): boolean {
  const all = choices(root);
  const first =
    all.find((el) => el.getAttribute("aria-checked") === "true") ??
    (list ? all.find((el) => el.matches('a[href*="/item/"]')) : undefined) ??
    all.find((el) => el.classList.contains("accent-gradient")) ??
    all.find((el) => !el.matches("input, textarea")) ??
    all[0];
  if (first) focusOn(first);
  return !!first;
}

/** Whether nothing that can be pressed has the focus. */
export function isLost(root: ParentNode = document): boolean {
  const at = document.activeElement;
  return !at || at === document.body || !root.contains(at) || at.matches('main, dialog, [role="dialog"]');
}

/** The arrows belong to a field while its text goes on that way. */
function inField(at: Element | null, way: Way): boolean {
  if (at instanceof HTMLInputElement && at.type === "range") return way === "ArrowLeft" || way === "ArrowRight";
  if (at instanceof HTMLTextAreaElement) {
    return way === "ArrowUp" || way === "ArrowLeft" ? at.selectionStart > 0 : at.selectionEnd < at.value.length;
  }
  if (at instanceof HTMLInputElement && ["text", "search", "url", "password", "email", ""].includes(at.type)) {
    if (way === "ArrowLeft") return (at.selectionStart ?? 0) > 0;
    if (way === "ArrowRight") return (at.selectionEnd ?? 0) < at.value.length;
  }
  return false;
}

/** The part of the page that scrolls, for reading where there is nothing to press. */
function scroll(root: HTMLElement, way: Way) {
  const inside = root.matches("dialog, [role=dialog]") ? (root.querySelector<HTMLElement>(".overflow-y-auto") ?? root) : root.querySelector<HTMLElement>("main");
  if (way === "ArrowUp" || way === "ArrowDown") inside?.scrollBy?.({ top: (way === "ArrowDown" ? 0.6 : -0.6) * inside.clientHeight, behavior: "smooth" });
}

function press(key: RemoteKey, repeat: boolean): boolean {
  const panel = openPanel();
  if (!panel && handlers.at(-1)?.(key, repeat)) return true;
  const root = panel ?? document.body;
  const at = document.activeElement as HTMLElement | null;
  if (isLost(root)) return begin(panel ?? document.querySelector("main") ?? root) || begin(root) || isWay(key);
  if (key === "Enter") {
    // The browser presses buttons and links; a box to tick wants Space.
    if (at instanceof HTMLInputElement && ["checkbox", "radio"].includes(at.type)) {
      at.click();
      return true;
    }
    return false;
  }
  if (inField(at, key)) return false;
  // Up and down stay in the menu, or out of it; it is to the left of the page.
  const menu = at!.closest("nav");
  const aside = key === "ArrowLeft" || key === "ArrowRight";
  const to = next(at!.getBoundingClientRect(), choices(root).filter((el) => el !== at && (aside || el.closest("nav") === menu)), key);
  const into = to?.closest("nav");
  if (to && into && into !== menu) focusOn(into.querySelector<HTMLElement>('[aria-current="page"]') ?? to);
  else if (to) focusOn(to);
  else scroll(root, key);
  return true;
}

/** Listen to the remote control. Returns how to stop. */
export function startRemote(): () => void {
  const onKey = (e: KeyboardEvent) => {
    if (!KEYS.includes(e.key) || e.ctrlKey || e.altKey || e.metaKey) return;
    if (press(e.key as RemoteKey, e.repeat)) e.preventDefault();
    // The player's own shortcuts would seek and turn the volume with these.
    if (isWay(e.key)) e.stopPropagation();
  };
  window.addEventListener("keydown", onKey, true);
  return () => window.removeEventListener("keydown", onKey, true);
}
