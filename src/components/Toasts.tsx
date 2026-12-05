import clsx from "clsx";
import { CircleAlert, CircleCheck, Info, X } from "lucide-react";
import { useToasts } from "@/stores/toasts";

const ICONS = { info: Info, success: CircleCheck, error: CircleAlert };

export function Toasts() {
  const { toasts, dismiss } = useToasts();
  return (
    <div className="pointer-events-none fixed right-5 bottom-24 z-50 flex w-96 flex-col gap-2" aria-live="polite">
      {toasts.map((t) => {
        const Icon = ICONS[t.kind];
        return (
          <div
            key={t.id}
            role={t.kind === "error" ? "alert" : "status"}
            className="pointer-events-auto flex animate-fade-up items-start gap-3 rounded-xl border border-line bg-surface-2/95 p-3.5 text-sm shadow-card backdrop-blur"
          >
            <Icon
              size={18}
              className={clsx(
                "mt-px shrink-0",
                t.kind === "error" && "text-danger",
                t.kind === "success" && "text-success",
                t.kind === "info" && "text-accent",
              )}
            />
            <span className="flex-1 leading-snug">{t.message}</span>
            <button type="button" aria-label="Dismiss" onClick={() => dismiss(t.id)} className="text-muted hover:text-fg">
              <X size={16} />
            </button>
          </div>
        );
      })}
    </div>
  );
}
