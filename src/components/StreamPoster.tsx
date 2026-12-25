import { useEffect, useState } from "react";
import clsx from "clsx";
import { Film } from "lucide-react";
import { hueOf } from "@/lib/items";

/** Poster, or a generated title card when there is none or it fails to load. */
export function StreamPoster({ src, title, className, captioned }: { src?: string; title: string; className?: string; captioned?: boolean }) {
  const [failed, setFailed] = useState(false);
  useEffect(() => setFailed(false), [src]);
  const hue = hueOf(title);
  return (
    <div className={clsx("relative aspect-[2/3] overflow-hidden rounded-xl bg-surface-2", className)}>
      {src && !failed ? (
        <img src={src} alt="" referrerPolicy="no-referrer" loading="lazy" decoding="async" onError={() => setFailed(true)} className="absolute inset-0 size-full object-cover" />
      ) : (
        <div
          aria-hidden
          className="absolute inset-0 flex flex-col justify-end p-3"
          style={{
            background: `radial-gradient(120% 90% at 15% 0%, hsl(${hue} 70% 58% / 0.55), transparent 60%), linear-gradient(160deg, hsl(${hue} 35% 22%), hsl(${(hue + 40) % 360} 30% 11%))`,
          }}
        >
          <Film className="absolute top-1/2 left-1/2 -translate-1/2 text-white/25" size={40} />
          {!captioned && <span className="font-display line-clamp-3 text-base leading-tight font-semibold text-white/90 drop-shadow">{title}</span>}
        </div>
      )}
    </div>
  );
}
