import { useOpenHistory } from "@/hooks/useOpenHistory";
import { t } from "@/i18n";
import { languageName, trackLabel } from "@/lib/format";
import { audioLanguage } from "@/services/episodeAudio";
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
  return (
    <Dialog open title={t("Choose an audio track")} onClose={close}
      footer={<div className="flex flex-wrap justify-end gap-2">
        <Button variant="ghost" onClick={close}>{t("Stay paused")}</Button>
        <Button onClick={() => {
          close();
          void chooseSource(review.location, snapshot.mediaTitle, Math.round(snapshot.position * 1000));
        }}>{t("Choose another source")}</Button>
      </div>}>
      <p className="mb-4 text-sm text-muted">
        {t("Could not match your {language} audio track. Choose a track to continue.", {
          language: languageName(review.language),
        })}
      </p>
      <div className="grid gap-2">
        {snapshot.tracks.filter((track) => track.kind === "audio").map((track) => (
          <Button key={track.id} className="h-auto! min-h-11 min-w-0 justify-start! py-2 text-left"
            onClick={() => review.choose(track.id)}>
            <span className="min-w-0 wrap-anywhere whitespace-normal">
              {!audioLanguage(track) && t("Unknown language") + " · "}{trackLabel(track)} · #{track.id}
            </span>
          </Button>
        ))}
      </div>
    </Dialog>
  );
}
