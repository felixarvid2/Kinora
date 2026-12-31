import { useEffect, useRef, useState } from "react";
import clsx from "clsx";
import { FOCUS_PREVIEW, type TvPreview } from "@/lib/tvPreview";
import { openPanel } from "@/lib/remote";
import { backend } from "@/services/backend";
import { isActive, usePlayer } from "@/stores/player";
import { useSettings } from "@/stores/settings";

// An in-memory JPEG of 24 frames, drawn once, without starting a second
// player or opening a stream. Drop the decoded image when focus moves.
function Clip({ item }: { item: number }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    let live = true;
    let timer: ReturnType<typeof setInterval> | undefined;
    let decoded: ImageBitmap | undefined;
    async function show() {
      const bytes = await backend.previewFrames(item);
      if (!bytes?.byteLength || !live) return;
      const image = await createImageBitmap(new Blob([bytes], { type: "image/jpeg" }));
      if (!live) return image.close();
      decoded = image;
      const ctx = canvas.current?.getContext("2d");
      if (!ctx) return;
      let frame = 0;
      const draw = () => {
        ctx.drawImage(image, (frame % 4) * 384, Math.floor(frame / 4) * 216, 384, 216, 0, 0, 384, 216);
        if (++frame >= 24) clearInterval(timer);
      };
      draw();
      ctx.canvas.hidden = false;
      timer = setInterval(draw, 125);
    }
    void show().catch(() => { /* Keep the still frame. */ });
    return () => { live = false; clearInterval(timer); decoded?.close(); };
  }, [item]);
  return <canvas hidden ref={canvas} width="384" height="216" className="col-start-1 row-start-1 aspect-video w-full" />;
}

export function TvFocusPreview() {
  const [view, setView] = useState<{ preview: TvPreview; left: boolean; space: number } | null>(null);
  const clip = useSettings(s => !s.settings?.interface.reduce_motion && s.settings?.library.generate_thumbnails);
  const playing = usePlayer(s => isActive(s.snapshot));
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout>;
    const clear = () => { clearTimeout(timer); setView(null); };
    const focus = (event: Event) => {
      clear();
      const at = event.target as HTMLElement;
      const preview = (event as CustomEvent<TvPreview>).detail;
      timer = setTimeout(() => {
        if (document.activeElement !== at || document.hidden || openPanel()) return;
        const rect = at.getBoundingClientRect();
        // Keep the focused artwork and its actions uncovered.
        const rem = parseFloat(getComputedStyle(document.documentElement).fontSize) || 16;
        const before = rect.left - 8 * rem;
        const after = innerWidth - rect.right - 3.5 * rem;
        const space = Math.max(before, after);
        if (space >= 14 * rem) setView({ preview, left: before > after, space });
      }, 900);
    };
    document.addEventListener(FOCUS_PREVIEW, focus);
    document.addEventListener("focusout", clear);
    document.addEventListener("visibilitychange", clear);
    window.addEventListener("blur", clear);
    return () => {
      clearTimeout(timer);
      document.removeEventListener(FOCUS_PREVIEW, focus);
      document.removeEventListener("focusout", clear);
      document.removeEventListener("visibilitychange", clear);
      window.removeEventListener("blur", clear);
    };
  }, []);
  if (!view) return null;
  const { preview: p, left } = view;
  const motion = clip && !playing && p.localId && !window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
  return <aside aria-hidden data-tv-preview style={{ maxWidth: view.space }} className={clsx(
    "pointer-events-none fixed bottom-10 z-10 w-[min(34vw,30rem)] overflow-hidden rounded-2xl border border-white/15 bg-surface shadow-2xl",
    left ? "left-28" : "right-10",
  )}>
    {(p.artwork || motion) && <div className="grid bg-surface-2">
      {p.artwork && <img key={p.artwork} hidden className="col-start-1 row-start-1 aspect-video w-full object-cover"
        alt="" referrerPolicy="no-referrer" src={p.artwork}
        onLoad={event => { event.currentTarget.hidden = false; }} />}
      {motion && <Clip key={p.localId} item={p.localId!} />}
    </div>}
    <div className="p-5">
      <div className="line-clamp-2 font-display text-xl font-semibold">{p.title}</div>
      {p.detail && <div className="mt-1 truncate text-sm text-accent">{p.detail}</div>}
      {p.description && <p className="mt-2 line-clamp-3 text-base leading-relaxed text-muted">{p.description}</p>}
    </div>
  </aside>;
}
