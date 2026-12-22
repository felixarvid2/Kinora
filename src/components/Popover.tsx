import { useEffect, useRef, useState, type ReactNode } from "react";
import clsx from "clsx";
import { useBack } from "@/lib/back";
import { isTv } from "@/lib/device";
import { begin, focusOn } from "@/lib/remote";

/** A button that opens a floating panel; closes on outside click or Escape. */
export function Popover({
  trigger,
  children,
  align = "right",
  side = "top",
}: {
  trigger: (open: boolean, toggle: () => void) => ReactNode;
  children: (close: () => void) => ReactNode;
  align?: "left" | "right";
  side?: "top" | "bottom";
}) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useBack(open, () => setOpen(false));
  useEffect(() => {
    if (!open) return;
    const onDown = (e: PointerEvent) => {
      if (!ref.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    document.addEventListener("pointerdown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("pointerdown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);
  // With a remote control the focus goes into the panel, and back to its button.
  useEffect(() => {
    if (!open || !isTv()) return;
    const button = document.activeElement as HTMLElement | null;
    const panel = ref.current?.querySelector('[role="dialog"]');
    if (panel) begin(panel);
    return () => {
      if (button?.isConnected) focusOn(button);
    };
  }, [open]);
  return (
    <div ref={ref} className="relative">
      {trigger(open, () => setOpen((o) => !o))}
      {open && (
        <div
          role="dialog"
          className={clsx(
            "absolute z-40 max-h-[60vh] min-w-64 animate-fade-up overflow-y-auto rounded-xl border border-line bg-surface-2 p-1.5 shadow-card",
            side === "top" ? "bottom-full mb-2" : "top-full mt-2",
            align === "right" ? "right-0" : "left-0",
            // A phone has no room beside the button: along the bottom.
            "phone:fixed phone:inset-x-2 phone:top-auto phone:bottom-2 phone:mx-auto phone:mb-0 phone:max-h-[80vh] phone:max-w-md phone:text-fg",
          )}
        >
          {children(() => setOpen(false))}
        </div>
      )}
    </div>
  );
}

export function MenuLabel({ children }: { children: ReactNode }) {
  return <div className="px-2.5 pt-2 pb-1 text-[11px] font-semibold tracking-[0.08em] text-faint uppercase">{children}</div>;
}

export function MenuItem({
  selected,
  onClick,
  children,
  hint,
}: {
  selected?: boolean;
  onClick: () => void;
  children: ReactNode;
  hint?: ReactNode;
}) {
  return (
    <button
      type="button"
      role="menuitemradio"
      aria-checked={!!selected}
      onClick={onClick}
      className={clsx(
        "flex w-full items-center gap-2.5 rounded-lg px-2.5 py-2 text-left text-sm touch:min-h-11 transition-colors",
        selected ? "bg-accent-soft text-fg" : "text-muted hover:bg-surface-3 hover:text-fg",
      )}
    >
      <span className={clsx("size-1.5 shrink-0 rounded-full", selected ? "accent-gradient" : "bg-transparent")} />
      <span className="flex-1 truncate">{children}</span>
      {hint && <span className="text-xs text-faint">{hint}</span>}
    </button>
  );
}
