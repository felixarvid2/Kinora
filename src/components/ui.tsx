// Small, reusable building blocks shared by every page.

import clsx from "clsx";
import { useState, type ButtonHTMLAttributes, type ReactNode } from "react";
import { RotateCcw, TriangleAlert, type LucideIcon } from "lucide-react";
import { t } from "@/i18n";

type Variant = "primary" | "secondary" | "ghost" | "danger";

export function Button({
  variant = "secondary",
  icon: Icon,
  className,
  children,
  ...props
}: ButtonHTMLAttributes<HTMLButtonElement> & { variant?: Variant; icon?: LucideIcon }) {
  return (
    <button
      type="button"
      className={clsx(
        "inline-flex h-9 shrink-0 items-center justify-center gap-2 rounded-lg px-4 whitespace-nowrap touch:h-10 text-sm font-medium transition-[background,opacity,transform] duration-150 active:scale-[0.98] disabled:pointer-events-none disabled:opacity-40",
        variant === "primary" && "accent-gradient text-white shadow-[0_8px_24px_-10px_var(--k-accent)] hover:brightness-110",
        variant === "secondary" && "bg-surface-2 text-fg hover:bg-surface-3",
        variant === "ghost" && "text-muted hover:bg-surface-2 hover:text-fg",
        variant === "danger" && "bg-danger/15 text-danger hover:bg-danger/25",
        className,
      )}
      {...props}
    >
      {Icon && <Icon size={16} strokeWidth={2.2} aria-hidden />}
      {children}
    </button>
  );
}

export function IconButton({
  icon: Icon,
  label,
  active,
  size = 18,
  className,
  ...props
}: ButtonHTMLAttributes<HTMLButtonElement> & { icon: LucideIcon; label: string; active?: boolean; size?: number }) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      aria-pressed={active}
      className={clsx(
        "inline-flex size-9 shrink-0 items-center justify-center rounded-lg transition-colors duration-150 disabled:pointer-events-none disabled:opacity-35",
        active ? "bg-accent-soft text-accent" : "text-muted hover:bg-surface-2 hover:text-fg",
        className,
      )}
      {...props}
    >
      <Icon size={size} strokeWidth={2} aria-hidden />
    </button>
  );
}

/** `pageName` names the page for screen readers when the title does not (a greeting). */
export function PageHeader({ title, subtitle, actions, pageName }: { title: string; subtitle?: string; actions?: ReactNode; pageName?: string }) {
  return (
    <header className="mb-8 flex items-end justify-between gap-6 phone:mb-5 phone:flex-wrap phone:gap-x-4 phone:gap-y-3">
      <div>
        <h1 className="font-display text-3xl font-semibold tracking-tight phone:text-2xl" data-page-name={pageName}>{title}</h1>
        {subtitle && <p className="mt-1.5 text-sm text-muted">{subtitle}</p>}
      </div>
      {actions && <div className="flex shrink-0 items-center gap-2 phone:shrink phone:flex-wrap">{actions}</div>}
    </header>
  );
}

export function Section({ title, action, children }: { title: string; action?: ReactNode; children: ReactNode }) {
  return (
    <section className="mb-10 animate-fade-up phone:mb-8">
      <div className="mb-4 flex items-center justify-between gap-3">
        <h2 className="text-lg font-semibold tracking-tight">{title}</h2>
        {action}
      </div>
      {children}
    </section>
  );
}

export function Card({ className, children }: { className?: string; children: ReactNode }) {
  return <div className={clsx("rounded-2xl border border-line bg-surface p-5 phone:p-4", className)}>{children}</div>;
}

/** `page` when it stands in for a whole page (nothing found, nothing
 *  playing): its title is then the page's level-one heading. */
export function EmptyState({
  icon: Icon,
  title,
  children,
  action,
  page = false,
}: {
  page?: boolean;
  icon: LucideIcon;
  title: string;
  children?: ReactNode;
  action?: ReactNode;
}) {
  return (
    <div className="flex flex-col items-center justify-center rounded-2xl border border-dashed border-line px-8 py-14 phone:px-5 phone:py-9 text-center">
      <div className="mb-4 flex size-12 items-center justify-center rounded-2xl bg-accent-soft text-accent">
        <Icon size={22} aria-hidden />
      </div>
      {page ? (
        <h1 className="text-base font-semibold">{title}</h1>
      ) : (
        <h2 className="text-base font-semibold">{title}</h2>
      )}
      {children && <div className="mt-1.5 max-w-md text-sm leading-relaxed text-muted">{children}</div>}
      {action && <div className="mt-5">{action}</div>}
    </div>
  );
}

/** What a page shows when its data could not be loaded: why, and a retry. */
export function ErrorState({ error, onRetry, page }: { error: Error; onRetry: () => unknown; page?: boolean }) {
  const [busy, setBusy] = useState(false);
  const retry = async () => {
    setBusy(true);
    try {
      await onRetry();
    } finally {
      setBusy(false);
    }
  };
  return (
    <div role="alert" className="mb-6">
      <EmptyState
        page={page}
        icon={TriangleAlert}
        title={t("This could not be loaded")}
        action={<Button icon={RotateCcw} disabled={busy} onClick={() => void retry()}>{t("Try again")}</Button>}
      >
        {error.message}
      </EmptyState>
    </div>
  );
}

export function Toggle({
  checked,
  onChange,
  label,
  description,
}: {
  checked: boolean;
  onChange: (v: boolean) => void;
  label: string;
  description?: string;
}) {
  return (
    <label className="flex cursor-pointer items-start justify-between gap-6 py-3">
      <span>
        <span className="block text-sm font-medium">{label}</span>
        {description && <span className="mt-0.5 block text-xs leading-relaxed text-muted">{description}</span>}
      </span>
      <button
        type="button"
        role="switch"
        aria-checked={checked}
        aria-label={label}
        onClick={() => onChange(!checked)}
        className={clsx(
          "relative mt-0.5 h-6 w-11 shrink-0 rounded-full transition-colors duration-200",
          checked ? "accent-gradient" : "bg-surface-3",
        )}
      >
        <span
          className={clsx(
            "absolute top-0.5 left-0.5 size-5 rounded-full bg-white shadow transition-transform duration-200",
            checked && "translate-x-5",
          )}
        />
      </button>
    </label>
  );
}

export function Field({ label, description, children }: { label: string; description?: string; children: ReactNode }) {
  return (
    <div className="flex items-start justify-between gap-6 py-3 phone:flex-col phone:gap-2.5">
      <div>
        <div className="text-sm font-medium">{label}</div>
        {description && <div className="mt-0.5 text-xs leading-relaxed text-muted">{description}</div>}
      </div>
      <div className="shrink-0 phone:max-w-full phone:min-w-0">{children}</div>
    </div>
  );
}

export function Select<T extends string>({
  value,
  onChange,
  options,
  label,
  disabled,
}: {
  disabled?: boolean;
  value: T;
  onChange: (v: T) => void;
  options: { value: T; label: string }[];
  label: string;
}) {
  return (
    <select
      disabled={disabled}
      aria-label={label}
      value={value}
      onChange={(e) => onChange(e.target.value as T)}
      className="h-9 min-w-44 rounded-lg phone:max-w-full phone:min-w-0 border border-line bg-surface-2 px-3 text-sm text-fg outline-none focus:border-accent"
    >
      {options.map((o) => (
        <option key={o.value} value={o.value}>
          {o.label}
        </option>
      ))}
    </select>
  );
}

export function TextInput({
  className,
  ...props
}: React.InputHTMLAttributes<HTMLInputElement>) {
  return (
    <input
      className={clsx(
        "h-9 rounded-lg border border-line bg-surface-2 px-3 text-sm text-fg outline-none placeholder:text-faint focus:border-accent",
        className,
      )}
      {...props}
    />
  );
}

/** A pill that toggles a filter on and off. */
export function Chip({ active, onClick, children, icon: Icon }: { active: boolean; onClick: () => void; children: ReactNode; icon?: LucideIcon }) {
  return (
    <button
      type="button"
      aria-pressed={active}
      onClick={onClick}
      className={clsx(
        "inline-flex h-8 shrink-0 items-center gap-1.5 rounded-full border px-3 text-xs font-medium transition-colors duration-150",
        active ? "border-accent/60 bg-accent-soft text-accent" : "border-line text-muted hover:border-fg/20 hover:text-fg",
      )}
    >
      {Icon && <Icon size={13} aria-hidden />}
      {children}
    </button>
  );
}

/** A segmented control for a small set of mutually exclusive views. */
export function Segmented<T extends string>({ value, onChange, options, label }: { value: T; onChange: (v: T) => void; options: { value: T; label: string }[]; label: string }) {
  return (
    <div role="radiogroup" aria-label={label} className="inline-flex rounded-lg bg-surface-2 p-0.5">
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="radio"
          aria-checked={value === o.value}
          onClick={() => onChange(o.value)}
          className={clsx(
            "h-8 rounded-md px-3 text-sm font-medium transition-colors duration-150",
            value === o.value ? "bg-surface-3 text-fg shadow-sm" : "text-muted hover:text-fg",
          )}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}
