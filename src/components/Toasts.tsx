import clsx from "clsx";
import { CircleAlert, CircleCheck, Info, X } from "lucide-react";
import { useToasts } from "@/stores/toasts";
import { t } from "@/i18n";

const ICONS = { info: Info, success: CircleCheck, error: CircleAlert };

export function Toasts() {
  const { toasts, dismiss } = useToasts();
  return (
    <div className="pointer-events-none fixed right-5 bottom-24 z-50 flex w-96 flex-col gap-2 phone:right-3 phone:bottom-32 phone:left-3 phone:mx-auto phone:w-auto phone:max-w-md" aria-live="polite">
      {toasts.map((item) => {
        const Icon = ICONS[item.kind];
        return (
          <div
            key={item.id}
            role={item.kind === "error" ? "alert" : "status"}
            className="pointer-events-auto flex animate-fade-up items-start gap-3 rounded-xl border border-line bg-surface-2/95 p-3.5 text-sm shadow-card backdrop-blur"
          >
            <Icon
              size={18}
              className={clsx(
                "mt-px shrink-0",
                item.kind === "error" && "text-danger",
                item.kind === "success" && "text-success",
                item.kind === "info" && "text-accent",
              )}
            />
            <span className="flex-1 leading-snug">{item.message}</span>
            <button type="button" aria-label={t("Dismiss")} onClick={() => dismiss(item.id)} className="text-muted hover:text-fg">
              <X size={16} />
            </button>
          </div>
        );
      })}
    </div>
  );
}
