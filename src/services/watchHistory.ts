export type Service = "trakt" | "anilist";
export type Direction = "import" | "export";
export type WatchTitle = {
  key: string;
  library: boolean;
  title: string;
  year: number | null;
  season: number | null;
  imdb: string | null;
};
export type Comparison = {
  ticket: string;
  local: WatchTitle;
  remote: string;
  changes: {
    import: number[];
    export: number[];
    protected: number[];
    progress: number | null;
    complete: boolean;
    restricted: boolean;
  };
};
export type Accounts = Record<Service, string | null>;
export type DeviceCode = { id: string; code: string; waitMs: number };
export type WatchRequest =
  | { action: "status" | "titles" }
  | { action: "disconnect" | "register"; service: Service }
  | { action: "activate"; service: Service; clientId?: number }
  | { action: "traktCode"; clientId: string }
  | { action: "traktPoll" | "cancel"; id: string }
  | { action: "connectAnime"; token: string }
  | { action: "preview"; service: Service; key: string; mediaId?: number }
  | { action: "apply"; ticket: string; direction: Direction };
export type WatchReplies = {
  status: Accounts;
  titles: WatchTitle[];
  register: null;
  activate: null;
  disconnect: null;
  traktCode: DeviceCode;
  traktPoll: { waitMs: number } | { name: string };
  cancel: null;
  connectAnime: { name: string };
  preview: Comparison;
  apply: { count: number };
};

export function animeID(input: string): number | undefined {
  const match = input.trim().match(/^(?:https:\/\/anilist\.co\/anime\/)?([1-9]\d{0,9})(?:\/[^?#\s]*)?$/i);
  if (!match || (input.includes("/") && !input.trim().toLowerCase().startsWith("https://anilist.co/anime/"))) return;
  const n = Number(match[1]);
  return n <= 2147483647 ? n : undefined;
}

// A compact, exact description. "1–4, 7" must never imply that 5 or 6 is included.
export function ranges(numbers: number[]) {
  const result: string[] = [];
  for (let i = 0; i < numbers.length; i++) {
    const start = numbers[i];
    while (i + 1 < numbers.length && numbers[i + 1] === numbers[i]! + 1) i++;
    result.push(start === numbers[i] ? String(start) : start + "–" + numbers[i]);
  }
  return result.join(", ");
}
