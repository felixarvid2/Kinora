/// <reference types="vite/client" />
// Swedish translations, one file per source file (`pages_ItemDetail.ts`
// holds the strings of `src/pages/ItemDetail.tsx`), merged here.

const parts = import.meta.glob<Record<string, string>>(["./*.ts", "!./index.ts"], { eager: true, import: "default" });

export const sv: Record<string, string> = Object.assign({}, ...Object.values(parts));
