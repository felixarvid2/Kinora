import { useEffect, useState } from "react";
import { t } from "@/i18n";
import { isAndroid } from "@/lib/device";
import { languageName } from "@/lib/format";
import { formatBytes } from "@/lib/items";
import { useLoad } from "@/hooks/useLoad";
import { backend } from "@/services/backend";
import { changePlan, inspectCopy, plans, refreshPlans, seriesOf, type Inspection } from "@/services/travel";
import { parseStreamLocation } from "@/services/streamResume";
import { episodeCode } from "@/services/openStreams";
import { removeCopy } from "@/services/offlineEpisodes";
import { toast } from "@/stores/toasts";
import type { Download } from "@/types/api";
import { Button, Select, Toggle } from "./ui";

export function TravelPanel({ copies, reload }: {copies: Download[]; reload: () => Promise<void>}) {
  const policy = useLoad(() => backend.travelPolicy(), []);
  const [results, setResults] = useState<Record<number, Inspection>>({});
  const [busy, setBusy] = useState(false);
  const [saved, setSaved] = useState(plans);
  useEffect(() => {
    const refresh = () => setSaved(plans());
    window.addEventListener("kinora:travel-updated", refresh);
    return () => window.removeEventListener("kinora:travel-updated", refresh);
  }, []);
  const used = copies.filter(d => d.travel).reduce((n,d) => n + d.receivedBytes, 0);
  const run = async (fn: () => Promise<void>) => {
    setBusy(true);
    try { await fn(); await reload(); }
    catch (e) { toast.error((e as Error).message); }
    finally { setBusy(false); }
  };
  const update = (patch: Partial<NonNullable<typeof policy.data>>) => run(async () => {
    if (policy.data) await backend.travelPolicy({...policy.data, ...patch});
    await policy.reload();
  });
  const check = () => run(async () => {
    setResults({});
    for (const d of copies) {
      if (d.kind === "track") continue;
      const result = d.status === "done" ? await inspectCopy(d).catch(() => ({status:"video" as const})) : {status:"video" as const};
      setResults(old => ({...old, [d.id]: result}));
    }
  });
  return <details className="mb-5 rounded-xl border border-line bg-surface px-4 py-3">
    <summary className="cursor-pointer font-semibold">{t("Travel mode")} · {formatBytes(used)}</summary>
    <div className="mt-4 grid gap-4 text-sm">
      <p className="text-muted">{t("Choose a series in Streams to keep upcoming episodes on this device. The queue refills while Kinora is open.")}</p>
      {policy.data && <>
        <label className="flex flex-wrap items-center justify-between gap-2">{t("Travel storage limit")}
          <Select label={t("Travel storage limit")} disabled={busy} value={String(policy.data.gib)}
            options={[1,2,5,10,20,50,100].map(n => ({value:String(n), label:n + " GiB"}))}
            onChange={v => void update({gib: Number(v)})} />
        </label>
        {isAndroid() && <Toggle label={t("Only refill while charging")} checked={policy.data.charging}
          onChange={v => void update({charging:v})} />}
      </>}
      {saved.map(p => <div key={p.location} className="flex flex-wrap items-center justify-between gap-2">
        <div><strong>{p.title}</strong> · {p.kind === "torrent" ? "BitTorrent" : "HTTPS"}
          <p className="text-muted">{t("Next episodes")} · {p.count} · {p.estimate ? "≈ " + formatBytes(p.estimate * p.count) : t("Size unknown")}</p>
          {p.targets?.map(location => {
            const episode = parseStreamLocation(location)?.episode;
            if (!episode || copies.some(d => d.streamLocation === location)) return null;
            return <p key={location} className="text-accent">
              {episodeCode(episode.season,episode.episode)} · {t("No offline copy. Refill or choose another source.")}
            </p>;
          })}
          <p>{p.tracks.audio && t("Audio") + " · " + languageName(p.tracks.audio.language)} {p.tracks.subtitle && t("Subtitles") + " · " + languageName(p.tracks.subtitle.language)}</p>
        </div>
        <Button onClick={() => {changePlan(p.location);setSaved(plans());}}>{t("Stop refilling")}</Button>
      </div>)}
      <div className="flex flex-wrap gap-2">
        {!!saved.length && <Button disabled={busy} onClick={() => void run(refreshPlans)}>{t("Refill now")}</Button>}
        <Button disabled={!copies.length || busy} onClick={check}>{busy ? t("Checking…") : t("Check before travelling")}</Button>
      </div>
      <div aria-live="polite" className="grid gap-2">
        {copies.map(d => {
          const r = results[d.id];
          if (!r) return null;
          const ready = r.status === "ready";
          const repair = d.travel && d.status === "done" && r.status === "video" &&
            saved.some(p => seriesOf(p.location) === seriesOf(d.streamLocation ?? ""));
          return <div key={d.id} className="border-t border-line pt-2">
            <strong>{d.title}</strong>
            <p className={ready ? "text-muted" : "text-danger"}>
              {d.status !== "done" ? t("Download incomplete") : r.status === "video" ? t("Cannot open copy. Download again.")
                : r.status === "audio" ? t("Selected audio missing") : r.status === "text" ? t("Selected subtitles missing") : t("Ready offline")}
              {r.audio && " · " + t("Audio") + " · " + languageName(r.audio)}
              {ready && (r.text ? " · " + t("Subtitles") + " · " + languageName(r.text) : " · " + t("No subtitles selected"))}
            </p>
            {repair && <Button disabled={busy} onClick={() => void run(async () => {
              if ((await backend.playerState())?.location === d.streamLocation) throw new Error(t("Stop playback first."));
              await removeCopy(d.id);
              await refreshPlans();
            })}>{t("Download again")}</Button>}
          </div>;
        })}
      </div>
    </div>
  </details>;
}
