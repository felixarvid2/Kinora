import { t } from "@/i18n";
import { qualityFromText, type AddonStream } from "@/services/openStreams";

// Only an active player verifies playback. A positive service report may
// cover a whole season pack, and a filename cannot establish codec support.
export function SourceEvidence({stream, verified, report}: {
  stream: AddonStream; verified: boolean; report?: string;
}) {
  const hints: string[] = [];
  if (verified) hints.push(t("Playback verified now"));
  else if (report) hints.push(t("Cache reported by {name}", { name: report }));
  if (stream.inspectedFile) hints.push(t("Filename checked in torrent metadata"));
  const quality = !["HTTPS", "Torrent"].includes(stream.quality) && stream.quality;
  const inferred: string[] = [];
  const reported: string[] = [];
  if (quality) {
    const fromFile = !stream.reportedQuality && qualityFromText(stream.filename) === quality;
    (fromFile ? inferred : reported).push(quality);
  }
  if (stream.container && !["torrent", "magnet"].includes(stream.container.toLowerCase())) {
    (stream.reportedContainer ? reported : inferred).push(stream.container.toUpperCase());
  }
  if (reported.length) hints.push(t("Provider reports {details}", {details: reported.join(", ")}));
  if (inferred.length) hints.push(t("Estimated from filename · {details}", {details: inferred.join(", ")}));
  if (!hints.length) return null;
  return <p className="mt-1 text-xs text-muted">{hints.join(" · ")}</p>;
}
