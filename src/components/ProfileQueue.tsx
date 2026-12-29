import { useState } from "react";
import { ArrowDown, ArrowUp, Check, ListPlus, Play, X } from "lucide-react";
import { useNavigate } from "react-router";
import { useLoad } from "@/hooks/useLoad";
import { t } from "@/i18n";
import { formatTime } from "@/lib/format";
import { backend } from "@/services/backend";
import { episodeCode } from "@/services/openStreams";
import { orderedQueue, profileKeyFor, saveQueue, useProfileRevision } from "@/services/profileQueue";
import { episodeKey, libraryStreams, quickPlay, type LibraryStream } from "@/services/streamLibrary";
import { parseStreamLocation } from "@/services/streamResume";
import { toast } from "@/stores/toasts";
import { playDownloaded, usePlayer } from "@/stores/player";
import type { ProfileValue, StreamCatalogueEntry } from "@/types/api";
import { VersionPicker } from "./VersionPicker";
import { Button, IconButton, Section } from "./ui";

export function QueueToggle({location, guide}: {location: string; guide: StreamCatalogueEntry}) {
  const change = useProfileRevision(s => s.value);
  const {data} = useLoad(() => backend.profileEntries(), [change]);
  const [busy, setBusy] = useState(false);
  if (!profileKeyFor(location)) return null;
  const queue = orderedQueue(data ?? []);
  const added = queue.some(entry => entry.location === location);
  const toggle = async () => {
    setBusy(true);
    try {
      const values: ProfileValue[] = [{kind: "queue", location, rank: added ? null : (queue.at(-1)?.rank ?? 0) + 1}];
      if (!added) {
        const {location, title, year, episodes} = guide;
        values.push({kind: "guide", location, title, year, episodes});
      }
      await saveQueue(values);
    } catch (e) { toast.error((e as Error).message); }
    finally { setBusy(false); }
  };
  return <Button className="mt-4 border border-line" icon={added ? Check : ListPlus} disabled={busy || !data}
    onClick={() => void toggle()}>{added ? t("Remove from profile queue") : t("Add to profile queue")}</Button>;
}

export function ProfileQueue({revision}: {revision: number}) {
  const change = useProfileRevision(s => s.value);
  const {data} = useLoad(async () => {
    const [entries, activity] = await Promise.all([backend.profileEntries(), backend.streamActivity()]);
    const queue = orderedQueue(entries);
    const guides = new Map(activity.catalogue.map(g => [g.location, g]));
    const pinned = queue.flatMap(({location}) => {
      const guide = guides.get(profileKeyFor(location) ?? "");
      return guide ? [guide] : [];
    });
    const library = await libraryStreams(pinned, activity, usePlayer.getState().snapshot);
    const titles = new Map(library.map(item => [item.location, item]));
    const queued = queue.map(({location}): LibraryStream => {
      const key = profileKeyFor(location) ?? location;
      const title = titles.get(key) ?? {location: key, title: parseStreamLocation(location)?.itemId ?? key, year: null, poster: null};
      const episode = parseStreamLocation(location)?.episode;
      if (!episode) return title;
      const resume = activity.playback.find(p => p.location === location && p.positionMs > 0);
      return {...title, episode, resume};
    });
    const next = library.filter(item => item.episode && !item.resume && (item.completed ?? 0) > 0 &&
      !queued.some(row => episodeKey(row) === episodeKey(item)));
    return {queue, queued, next};
  }, [revision, change]);
  if (!data) return null;
  const {queue, queued, next} = data;
  const move = async (index: number, to: number) => {
    try {
      const items = [...queue];
      const [moved] = items.splice(index, 1);
      if (!moved) return;
      if (to < 0) await saveQueue([{...moved, rank: null}]);
      else {
        items.splice(to, 0, moved);
        await saveQueue(items.map((entry,i) => ({...entry, rank: i+1})));
      }
    } catch (e) { toast.error((e as Error).message); }
  };
  return <>
    {queued.length > 0 && <Section title={t("Profile queue")}>
      <ol className="space-y-2">{queued.map((item, index) =>
        <li key={queue[index]!.location} className="flex items-center gap-1 rounded-xl border border-line bg-surface px-2 py-2">
          <QueueItem item={item} />
          <div className="flex shrink-0">
            <IconButton icon={ArrowUp} disabled={!index} label={t("Move up")} onClick={() => void move(index, index-1)} />
            <IconButton icon={ArrowDown} disabled={index === queue.length-1} label={t("Move down")} onClick={() => void move(index, index+1)} />
            <IconButton icon={X} label={t("Remove from profile queue")} onClick={() => void move(index, -1)} />
          </div>
        </li>)}
      </ol>
    </Section>}
    {next.length > 0 && <Section title={t("Next from Streams")}>
      <div className="grid gap-3 md:grid-cols-2">{next.map(item =>
        <div key={item.location} className="min-w-0 rounded-xl border border-line bg-surface p-3">
          <QueueItem item={item} />
        </div>)}</div>
    </Section>}
  </>;
}

function QueueItem({item}: {item: LibraryStream}) {
  const navigate = useNavigate();
  const key = episodeKey(item);
  const episode = item.episode && episodeCode(item.episode.season, item.episode.episode);
  const [busy, setBusy] = useState(false);
  const play = async () => {
    setBusy(true);
    try {
      if (key) {
        const copy = (await backend.downloads()).find(d => d.streamLocation === key && d.status === "done");
        if (copy) {
          await playDownloaded(copy.id, key);
          navigate("/player");
          return;
        }
      }
      navigate("/streams", {state: {streamTitle: key ? quickPlay(item) : item}});
    } catch (e) { toast.error((e as Error).message); }
    finally { setBusy(false); }
  };
  return <div className="min-w-0 flex-1">
    <button className="flex w-full items-center gap-3 px-2 py-1 text-left" disabled={busy} onClick={() => void play()}>
      <Play className="shrink-0 text-accent" size={18} />
      <span className="min-w-0">
        <span className="block truncate text-sm font-semibold">{item.title}</span>
        <span className="text-xs text-muted">{[episode, item.resume && formatTime(item.resume.positionMs / 1000)].filter(Boolean).join(" · ")}</span>
      </span>
    </button>
    {key && <VersionPicker location={key} title={item.title + (episode ? " · " + episode : "")} />}
  </div>;
}
