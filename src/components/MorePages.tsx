import { useEffect, useRef } from "react";
import { LoaderCircle } from "lucide-react";
import { Button } from "@/components/ui";
import { t } from "@/i18n";

/** The end of a partly loaded grid: more load as it scrolls into view, or
 *  with the button (keyboard users, or no IntersectionObserver). */
export function MorePages({ shown, total, loading, onMore }: { shown: number; total: number; loading: boolean; onMore: () => void }) {
  const marker = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = marker.current;
    if (!el || typeof IntersectionObserver === "undefined") return;
    const seen = new IntersectionObserver((entries) => entries.some((e) => e.isIntersecting) && onMore(), { rootMargin: "800px" });
    seen.observe(el);
    return () => seen.disconnect();
  }, [onMore]);
  return (
    <div ref={marker} className="mt-8 flex flex-col items-center gap-3 text-sm text-muted">
      <span>{t("Showing {n} of {total}", { n: shown, total })}</span>
      <Button onClick={onMore} disabled={loading} icon={loading ? LoaderCircle : undefined}>
        {t("Load more")}
      </Button>
    </div>
  );
}
