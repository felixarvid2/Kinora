import { isTv } from "./device";

export type TvPreview = {
  title: string;
  detail?: string;
  description?: string | null;
  artwork?: string | null;
  localId?: number;
};

export const FOCUS_PREVIEW = "kinora:focus-preview";

// Only the currently focused card creates a preview. Nothing is fetched
// by a card render or while moving the remote through a row.
export function previewOnFocus(event: React.FocusEvent<HTMLElement>, preview: TvPreview) {
  if (!isTv() || event.currentTarget !== event.target) return;
  event.currentTarget.dispatchEvent(new CustomEvent(FOCUS_PREVIEW, { detail: preview, bubbles: true }));
}
