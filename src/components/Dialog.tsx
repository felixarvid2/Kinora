import { useEffect, useRef, type ReactNode } from "react";
import { X } from "lucide-react";
import { IconButton } from "./ui";
import { useBack } from "@/lib/back";
import { t } from "@/i18n";

/** A modal dialog built on <dialog>, so focus trapping and Escape come from the browser. */
export function Dialog({ open, title, onClose, children, footer }: { open: boolean; title: string; onClose: () => void; children: ReactNode; footer?: ReactNode }) {
  const ref = useRef<HTMLDialogElement>(null);
  useBack(open, onClose);
  useEffect(() => {
    const d = ref.current;
    if (!d) return;
    if (open && !d.open) d.showModal?.();
    if (!open && d.open) d.close?.();
  }, [open]);
  return (
    <dialog
      ref={ref}
      onClose={onClose}
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
      aria-label={title}
      className="m-auto w-[min(560px,92vw)] phone:w-[min(640px,96vw)] phone:max-w-none phone:max-h-none rounded-2xl border border-line bg-surface p-0 text-fg shadow-card backdrop:bg-black/60 backdrop:backdrop-blur-sm"
    >
      {open && (
        <div className="flex max-h-[85vh] flex-col phone:max-h-[94vh]">
          <div className="flex items-center justify-between border-b border-line px-6 py-4 phone:px-4 phone:py-2">
            <h2 className="min-w-0 truncate text-base font-semibold">{title}</h2>
            <IconButton icon={X} label={t("Close")} onClick={onClose} />
          </div>
          <div className="overflow-y-auto px-6 py-5 phone:p-4">{children}</div>
          {footer && <div className="flex justify-end gap-2 border-t border-line px-6 py-4 phone:px-4 phone:py-3">{footer}</div>}
        </div>
      )}
    </dialog>
  );
}
