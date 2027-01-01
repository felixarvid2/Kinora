import { useOpenHistory } from "@/hooks/useOpenHistory";
import { t } from "@/i18n";
import { languageName } from "@/lib/format";
import { TrackName, TrackSamples, TrackScope } from "./TrackOptions";
import { usePlayer } from "@/stores/player";
import { Dialog } from "./Dialog";
import { Button } from "./ui";

// Keep the new file paused until the viewer explicitly chooses a substitute.
export function AudioChoiceDialog() {
  const review = usePlayer((p) => p.audioReview);
  const snapshot = usePlayer((p) => review && p.snapshot);
  const chooseSource = useOpenHistory({ chooseSource: true });
  if (!review || !snapshot || snapshot.location !== review.location || snapshot.idle || snapshot.resumeReview) return null;
  const close = () => review.choose();
  const kind = review.subtitle ? "subtitle" : "audio";
  return (
    <Dialog open title={review.subtitle ? t("Choose a subtitle track") : t("Choose an audio track")} onClose={close}
      footer={<div className="flex flex-wrap justify-end gap-2">
        <Button variant="ghost" onClick={close}>{t("Stay paused")}</Button>
        <Button onClick={() => {
          close();
          void chooseSource(review.location, snapshot.mediaTitle, Math.round(snapshot.position * 1000));
        }}>{t("Choose another source")}</Button>
      </div>}>
      <p className="mb-4 text-sm text-muted">
        {review.subtitle ? t("No matching {language} subtitle variant. Choose a track or continue without subtitles.", {
          language: languageName(review.language),
        }) : t("Could not match your {language} audio track. Choose a track to continue.", {
          language: languageName(review.language),
        })}
      </p>
      {!review.subtitle && <TrackScope s={snapshot} />}
      <TrackSamples s={snapshot} kind={kind} />
      <div className="grid gap-2">
        {review.subtitle && <Button onClick={() => review.choose(null)}>{t("Off")}</Button>}
        {snapshot.tracks.filter((track) => track.kind === kind).map((track) => (
          <Button key={track.id} className="h-auto! min-h-11 min-w-0 justify-start! py-2 text-left"
            onClick={() => review.choose(track.id)}>
            <span className="min-w-0 wrap-anywhere whitespace-normal">
              <TrackName track={track} />
            </span>
          </Button>
        ))}
      </div>
    </Dialog>
  );
}
