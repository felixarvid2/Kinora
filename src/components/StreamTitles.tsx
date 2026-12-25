import { useState } from "react";
import { useNavigate } from "react-router";
import { Bookmark, BookmarkCheck, LoaderCircle, Popcorn } from "lucide-react";
import { useLoad } from "@/hooks/useLoad";
import { t } from "@/i18n";
import { backend } from "@/services/backend";
import { parseStreamTitle } from "@/services/streamResume";
import { useSettings } from "@/stores/settings";
import { toast } from "@/stores/toasts";
import type { StreamTitle } from "@/types/api";
import { StreamPoster } from "./StreamPoster";
import { Button, ErrorState, Section } from "./ui";

export function SaveStreamTitle({ item }: { item: StreamTitle }) {
  const { data, error, reload } = useLoad(() => backend.streamTitles(item.location), [item.location]);
  const [busy, setBusy] = useState(false);
  const saved = !!data?.some((s) => s.location === item.location);
  const series = parseStreamTitle(item.location)?.type === "series";

  const toggle = async () => {
    setBusy(true);
    try {
      await backend.setStreamTitle(item, !saved);
      await reload();
      toast.info(saved ? t("Removed from library") : series ? t("Saved to TV Shows") : t("Saved to Movies"));
    } catch (e) {
      toast.error((e as Error).message);
    } finally { setBusy(false); }
  };

  if (error) return <ErrorState error={error} onRetry={reload} />;
  return (
    <Button className="mt-4 border border-line" variant={saved ? "secondary" : "primary"}
      icon={busy ? LoaderCircle : saved ? BookmarkCheck : Bookmark}
      disabled={!data || busy} aria-pressed={saved} onClick={() => void toggle()}>
      {saved
        ? series ? t("Remove from TV Shows") : t("Remove from Movies")
        : series ? t("Save series to TV Shows") : t("Save to Movies")}
    </Button>
  );
}

export function StreamTitles({ items }: { items: StreamTitle[] }) {
  const navigate = useNavigate();
  const online = useSettings((s) => s.settings?.metadata.online_lookup);
  if (!items.length) return null;
  return (
    <Section title={t("From Streams")}>
      <div className="grid grid-cols-[repeat(auto-fill,minmax(145px,1fr))] gap-x-4 gap-y-6 phone:grid-cols-2">
        {items.map((item) => (
          <button type="button" key={item.location} aria-label={t("Open {title}", { title: item.title })}
            className="group min-w-0 self-start rounded-xl text-left focus-visible:outline-2 focus-visible:outline-accent"
            onClick={() => navigate("/streams", { state: { streamTitle: item } })}>
            <div className="relative rounded-xl ring-1 ring-line group-hover:ring-accent">
              <StreamPoster captioned src={online ? item.poster ?? undefined : undefined} title={item.title} />
              <span className="absolute top-2 right-2 rounded-full bg-black/75 p-2 text-accent"><BookmarkCheck size={16} aria-hidden /></span>
            </div>
            <span className="mt-2 line-clamp-2 text-sm font-semibold">{item.title}</span>
            <span className="mt-1 flex items-center gap-1.5 text-xs text-muted">
              <Popcorn size={13} aria-hidden />
              {[item.year, parseStreamTitle(item.location)?.type === "series" ? t("TV series") : t("Film")].filter(Boolean).join(" · ")}
            </span>
          </button>
        ))}
      </div>
    </Section>
  );
}
