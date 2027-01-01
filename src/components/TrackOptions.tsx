import { useEffect, useRef, useState } from "react";
import { t } from "@/i18n";
import { languageName, trackLabel } from "@/lib/format";
import { pictureSubtitle } from "@/lib/subtitles";
import { backend } from "@/services/backend";
import { audioLanguage, audioRole, dubbed } from "@/services/episodeAudio";
import { choice, preferences, setEpisodeScope, type TrackKey } from "@/services/seriesTracks";
import { activeTrackKey, usePlayer } from "@/stores/player";
import type { PlaybackSnapshot, Track } from "@/types/api";
import { Button, Toggle } from "./ui";

export function TrackScope({ s }: { s: PlaybackSnapshot }) {
  const [scope, setScope] = useState<{ key: TrackKey; episode: boolean; location: string }>();
  const [error, setError] = useState(false);
  const location = s.location;
  const ready = !!location && !s.idle && !s.checkingResume && !s.resumeReview && !s.buffering && !!s.tracks.length;
  const current = usePlayer(p => p.queue?.current);
  useEffect(() => {
    if (!location || !ready) return;
    let active = true;
    const update = () => void activeTrackKey(location).then(key => {
      if (!active) return;
      setScope(key && key.episode !== "movie" ? { key, location, episode: !!preferences(location, key).override } : undefined);
    });
    update();
    window.addEventListener("kinora-track-scope", update);
    return () => { active = false; window.removeEventListener("kinora-track-scope", update); };
  }, [location, ready, current]);
  if (!scope || scope.location !== location) return null;
  const label = t("Save changes for this episode only");
  return <div className="mb-1 max-w-80 px-2.5 py-2 text-sm">
    <Toggle label={label} checked={scope.episode}
      description={scope.episode ? t("Turn off to clear this episode’s exceptions.")
        : t("Track and timing changes apply to the series.")}
      onChange={enabled => {
        if (!setEpisodeScope(scope.key, enabled)) { setError(true); return; }
        setError(false);
        window.dispatchEvent(new Event("kinora-track-scope"));
      }} />
    {error && <p role="alert">{t("Could not save this preference.")}</p>}
  </div>;
}

export function trackSummary(track: Track) {
  const language = audioLanguage(track);
  const prefix = language ? languageName(language) : t("Unknown language") + " #" + track.id;
  const selected = choice(track);
  const role = audioRole(track);
  const label = track.kind === "subtitle"
    ? selected?.forced || track.forced ? t("Selected dialogue only")
      : selected?.sdh || track.hearingImpaired ? t("Hearing impaired") : t("Regular subtitles")
    : role === "commentary" ? t("Commentary") : role === "description" ? t("Audio description")
      : dubbed(track) ? t("Dubbed") : t("Main audio");
  return prefix.charAt(0).toUpperCase() + prefix.slice(1) + " · " + label;
}

export function TrackName({ track }: { track: Track }) {
  return <>
    <span className="block truncate">{trackSummary(track)}</span>
    <span className="block truncate text-xs text-muted">{trackLabel(track)}</span>
  </>;
}

function firstCue(data: ArrayBuffer) {
  const text = new TextDecoder().decode(data).replaceAll("\r", "");
  return text.split(/\n\n+/).filter(block => block.includes("-->"))
    .map(block => block.split("\n").slice(1).join(" ").replace(/<[^>]*>/g, "").trim())
    .filter(Boolean).slice(0, 2).join(" · ").slice(0, 240);
}

export function TrackSamples({ s, kind }: { s: PlaybackSnapshot; kind: "audio" | "subtitle" }) {
  const unknown = s.tracks.filter(track => track.kind === kind && !audioLanguage(track));
  if (s.castDevice || !s.location || unknown.length < 2) return null;
  const available = unknown.filter(track => !track.external && (kind === "audio" || !pictureSubtitle(track.codec)));
  return available.length ? <Samples key={s.location} tracks={available} location={s.location} kind={kind} paused={s.paused} /> : null;
}

function Samples({ tracks, location, kind, paused }: {
  tracks: Track[]; location: string; kind: "audio" | "subtitle"; paused: boolean;
}) {
  const [busy, setBusy] = useState<number>();
  const [message, setMessage] = useState("");
  const audio = useRef<AudioContext | null>(null);
  const generation = useRef(0);
  useEffect(() => () => {
    generation.current++;
    void audio.current?.close();
    audio.current = null;
  }, []);
  async function sample(id: number) {
    const owner = ++generation.current;
    setBusy(id);
    setMessage("");
    try {
      if (kind === "audio") {
        void audio.current?.close();
        audio.current = new AudioContext();
        await audio.current.resume();
      }
      if (generation.current !== owner) return;
      const bytes = await backend.playbackSample(location, { kind, id });
      if (generation.current !== owner) return;
      if (!bytes?.byteLength) throw new Error();
      const context = audio.current;
      if (kind === "audio" && context) {
        const pcm = new Int16Array(bytes);
        const buffer = context.createBuffer(1, pcm.length, 16000);
        const samples = buffer.getChannelData(0);
        for (let i = 0; i < pcm.length; i++) samples[i] = pcm[i]! / 32768;
        const source = context.createBufferSource();
        source.buffer = buffer;
        source.connect(context.destination);
        source.start();
        source.onended = () => { if (owner === generation.current) setMessage(""); };
        setMessage(t("Playing sample #{id}", { id }));
      } else {
        const cue = firstCue(bytes);
        setMessage(cue ? "#" + id + " · " + cue : t("No dialogue nearby. Try another scene."));
      }
    } catch {
      if (generation.current === owner) setMessage(t("Preview unavailable for this source."));
    } finally {
      if (generation.current === owner) setBusy(undefined);
    }
  }
  return <div className="my-1 rounded-lg bg-surface-3 p-2 text-sm">
    <p>{kind === "audio" ? t("Compare audio · 6 seconds") : t("Compare subtitle samples")}</p>
    {kind === "audio" && !paused
      ? <Button onClick={() => void usePlayer.getState().send({ type: "pause" })}>{t("Pause to compare")}</Button>
      : <div className="mt-1 flex flex-wrap gap-1">{tracks.map(track =>
          <Button key={track.id} disabled={busy != null} onClick={() => void sample(track.id)}>
            {t("Preview #{id}", { id: track.id })}{busy === track.id && "…"}
          </Button>)}</div>}
    <p role="status" className="mt-1 max-w-80 whitespace-normal wrap-anywhere text-muted">{message}</p>
  </div>;
}
