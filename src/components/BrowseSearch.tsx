import { useState, useEffect } from "react";
import clsx from "clsx";
import { useBack } from "@/lib/back";
import { isTv } from "@/lib/device";
import { TextInput } from "./ui";

// A focused editor can open Android TV's keyboard even if focus came
// from an arrow key. Only mount the editor in response to OK or a click.
export function BrowseSearch({ id, label, placeholder = label, value, onChange, className, onBack }: {
  id?: string;
  placeholder?: string;
  label: string;
  value: string;
  onChange: (value: string) => void;
  className: string;
  onBack?: () => void;
}) {
  const [mode, setMode] = useState<"browse" | "edit" | "return">("browse");
  const editing = mode === "edit";
  useBack(editing || !!onBack, () => {
    if (editing) setMode("return");
    else onBack?.();
  });
  useEffect(() => {
    if (!editing) return;
    // The IME usually consumes Back before the activity receives it.
    const closed = () => setMode("return");
    window.addEventListener("kinora:keyboard-hidden", closed);
    return () => window.removeEventListener("kinora:keyboard-hidden", closed);
  }, [editing]);

  if (isTv() && !editing) {
    return (
      <button type="button" id={id} aria-label={label} autoFocus={mode === "return"}
        className={clsx("truncate rounded-lg border border-line bg-surface-2 text-left text-sm",
          value ? "text-fg" : "text-faint", className)}
        onClick={() => setMode("edit")}
        onKeyDown={(event) => {
          if (event.key !== "Enter") return;
          event.preventDefault();
          event.stopPropagation();
          if (!event.repeat) setMode("edit");
        }}>
        {value || label}
      </button>
    );
  }
  return (
    <TextInput type="search" id={id} aria-label={label} placeholder={placeholder} className={className}
      value={value} onChange={(event) => onChange(event.target.value)}
      autoFocus={editing} onBlur={editing ? () => setMode("browse") : undefined}
      onKeyDown={(event) => {
        if (!editing || event.nativeEvent.isComposing || !["Enter", "Escape"].includes(event.key)) return;
        event.preventDefault();
        if (!event.repeat) setMode("return");
      }} />
  );
}
