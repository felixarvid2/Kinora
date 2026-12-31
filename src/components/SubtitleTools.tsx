import { useEffect, useRef, useState } from "react";
import { AudioLines, Languages } from "lucide-react";
import { t } from "@/i18n";
import { pictureSubtitle } from "@/lib/subtitles";
import { trackLabel } from "@/lib/format";
import { languageKey } from "@/lib/languages";
import { backend } from "@/services/backend";
import { rememberExternal, usePlayer } from "@/stores/player";
import { useSettings } from "@/stores/settings";
import { toast } from "@/stores/toasts";
import type { PlaybackSnapshot } from "@/types/api";
import { Dialog } from "./Dialog";
import { Button, Toggle } from "./ui";

/** Nothing starts on open. Closing cancels extraction and any unsent batches. */
export function SubtitleTools({ s, onClose }: { s: PlaybackSnapshot; onClose: () => void }) {
  const endpoint = useSettings(x => x.settings?.subtitles.translation_endpoint);
  const primary = s.tracks.find(track => track.kind === "subtitle" && track.id === s.subtitleTrack);
  const [second, setSecond] = useState(true);
  const [pending, setPending] = useState<"sync" | "translate" | null>(null);
  const [percent, setPercent] = useState(0);
  const [suggestion, setSuggestion] = useState<number | null>(null);
  const [error, setError] = useState("");
  const active = useRef<AbortController | null>(null);
  const location = s.location;
  const send = usePlayer(x => x.send);
  const audio = s.audioTrack;
  const opened = useRef(s);

  useEffect(() => () => active.current?.abort(), []);
  useEffect(() => {
    const before = opened.current;
    if (before.location !== location || before.audioTrack !== audio
      || (pending !== "translate" && before.subtitleTrack !== s.subtitleTrack)) {
      active.current?.abort();
      onClose();
    }
  }, [audio, location, onClose, pending, s.subtitleTrack]);
  function close() {
    active.current?.abort();
    onClose();
  }

  const run = async (type: "sync" | "translate") => {
    if (!location || !primary || pending || (type === "translate" ? !endpoint : audio == null)) return;
    const controller = new AbortController();
    active.current = controller;
    setPercent(0);
    setPending(type);
    setError("");
    setSuggestion(null);
    const target = { location, secondary: type === "translate" && second };
    const action = type === "translate" ? { type, address: endpoint! } : { type, audio: audio! };
    try {
      const ms = await backend.subtitleTool(target, primary.id, action, controller.signal,
        value => { if (!controller.signal.aborted) setPercent(value); });
      if (controller.signal.aborted) return;
      if (type === "sync" && ms != null && Number.isFinite(ms)) {
        setSuggestion(ms);
      } else if (type === "translate" && ms === null) {
        void rememberExternal(s, second);
        toast.success(t("Swedish subtitles loaded."));
        close();
      }
    } catch {
      if (!controller.signal.aborted) setError(type === "sync"
        ? t("No reliable match. Try a scene with more dialogue, a separate subtitle file or adjust the delay manually.")
        : t("Could not translate this track. Check the service or try a separate subtitle file. The original is unchanged."));
    } finally {
      if (!controller.signal.aborted) setPending(null);
    }
  };

  const ms = Math.round(s.subtitleDelay * 1000);
  const adjust = (seconds: number) => {
    const current = usePlayer.getState().snapshot;
    if (current?.location !== location || current?.subtitleTrack !== s.subtitleTrack || current?.audioTrack !== audio) return;
    void send({ type: "set_subtitle_delay", seconds });
    setSuggestion(null);
  };
  return <Dialog open title={t("Subtitle timing and translation")} onClose={close}
    footer={<Button onClick={close}>{pending ? t("Cancel") : t("Close")}</Button>}>
    {primary && <p className="mb-3 text-sm text-muted">{trackLabel(primary)}</p>}
    <div className="flex flex-wrap items-center justify-between gap-2">
      <span className="text-sm">{t("Subtitle delay")} <b className="tabular-nums">{ms} ms</b></span>
      <div className="flex gap-2">
        <Button disabled={!!pending} onClick={() => adjust((ms-100)/1000)}>−100 ms</Button>
        <Button disabled={!!pending} onClick={() => adjust((ms+100)/1000)}>+100 ms</Button>
        <Button disabled={!!pending} variant="ghost" onClick={() => adjust(0)}>{t("Reset")}</Button>
      </div>
    </div>
    {!primary || pictureSubtitle(primary.codec)
      ? <p className="mt-4 text-sm text-muted">{t("Select a text subtitle for automatic timing or translation.")}</p>
      : <>
        <div className="my-4 space-y-3 border-y border-line py-4">
          <p className="text-sm text-muted">{t("Compare up to 100 seconds of dialogue on this device. Review the suggested delay before applying it.")}</p>
          <Button icon={AudioLines} disabled={!!pending || audio == null} onClick={() => void run("sync")}>
            {pending === "sync" ? t("Analysing audio…") : t("Match to audio")}
          </Button>
          {suggestion != null && <div role="status" className="flex flex-wrap items-center justify-between gap-2 text-sm">
            {t("Suggested delay {ms} ms", { ms: suggestion })}
            <Button variant="primary" onClick={() => adjust(suggestion/1000)}>{t("Apply delay")}</Button>
          </div>}
        </div>
        <h3 className="mb-2 text-sm font-semibold">{t("Translate to Swedish")}</h3>
        {!endpoint ? <p className="text-sm text-muted">{t("Add your LibreTranslate address in Settings → Subtitles to enable translation.")}</p>
          : languageKey(primary.language ?? "") === "sv" ? <p className="text-sm text-muted">{t("The selected subtitle is already Swedish.")}</p>
          : <>
            <p className="break-all text-sm text-muted">{t("Send the text of this subtitle track to {address} for machine translation?", { address: endpoint })}</p>
            {!primary.external && <p className="mt-2 text-sm text-muted">{t("Extracting an embedded track can read the entire stream and use extra data.")}</p>}
            {!pending && <Toggle label={t("Keep the original and show Swedish as a second subtitle")} checked={second} onChange={setSecond} />}
            {pending === "translate" && <progress className="my-2 w-full" aria-label={t("Translate to Swedish")} value={percent} max={100} />}
            <Button icon={Languages} disabled={!!pending} onClick={() => void run("translate")}>
              {pending === "translate" ? t("Translating…") + " " + percent + "%" : t("Send text and translate")}
            </Button>
          </>}
      </>}
    {error && <p className="mt-3 text-sm text-danger" role="alert">{error}</p>}
  </Dialog>;
}
