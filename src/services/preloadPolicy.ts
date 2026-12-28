import { profileKey } from "@/lib/profile";

const key = profileKey("kinora.preload.mobile");
export type MobileBudget = "off" | "metadata" | "2" | "8";
export function mobileBudget(): MobileBudget {
  try {
    const value = localStorage.getItem(key);
    if (value === "metadata" || value === "2" || value === "8") return value;
  } catch { /* Fail closed. */ }
  return "off";
}
export function setMobileBudget(value: MobileBudget) {
  localStorage.setItem(key, value);
  window.dispatchEvent(new Event("kinora-preload-policy"));
}
