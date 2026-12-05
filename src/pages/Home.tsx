import { useEffect, useState } from "react";
import { useNavigate } from "react-router";
import { Clock, FolderPlus, FolderOpen, Globe, History, Play, Sparkles } from "lucide-react";
import { Button, EmptyState, PageHeader, Section } from "@/components/ui";
import { backend } from "@/services/backend";
import { displayName, formatTime, relativeTime } from "@/lib/format";
import type { HistoryEntry, PlaybackPosition } from "@/types/api";
import { usePlayer } from "@/stores/player";
import { useLibraries } from "@/stores/libraries";
import { openFileDialog } from "@/hooks/usePlayerShortcuts";

function greeting(): string {
  const h = new Date().getHours();
  return h < 5 ? "Good night" : h < 12 ? "Good morning" : h < 18 ? "Good afternoon" : "Good evening";
}

export function HomePage() {
  const [resume, setResume] = useState<PlaybackPosition[]>([]);
  const [history, setHistory] = useState<HistoryEntry[]>([]);
  const location = usePlayer((p) => p.snapshot?.location);
  const libraries = useLibraries((l) => l.libraries);
  const navigate = useNavigate();

  useEffect(() => {
    // Reload whenever playback starts or stops.
    void backend.continueWatching(12).then(setResume).catch(() => undefined);
    void backend.playbackHistory(12).then(setHistory).catch(() => undefined);
  }, [location]);

  const open = async (loc: string, resumeIt = true) => {
    if (await usePlayer.getState().open(loc, resumeIt)) navigate("/player");
  };

  return (
    <>
      <PageHeader
        title={greeting()}
        subtitle="Play anything, straight from disk or the network."
        actions={
          <>
            <Button icon={Globe} onClick={() => navigate("/network")}>Open URL</Button>
            <Button icon={FolderOpen} variant="primary" onClick={() => void openFileDialog().then(() => navigate("/player"))}>
              Open file
            </Button>
          </>
        }
      />

      <Section title="Continue watching">
        {resume.length ? (
          <div className="grid grid-cols-[repeat(auto-fill,minmax(260px,1fr))] gap-4">
            {resume.map((p) => {
              const pct = p.durationMs ? Math.min(100, (p.positionMs / p.durationMs) * 100) : 0;
              return (
                <button
                  key={p.location}
                  type="button"
                  onClick={() => void open(p.location)}
                  className="group relative flex h-36 flex-col justify-end overflow-hidden rounded-2xl border border-line bg-gradient-to-br from-surface-2 to-surface p-4 text-left transition-transform duration-200 hover:-translate-y-0.5 hover:border-accent/40"
                >
                  <div className="absolute top-4 right-4 flex size-10 items-center justify-center rounded-full bg-surface-3 text-fg opacity-0 transition-opacity group-hover:opacity-100">
                    <Play size={16} fill="currentColor" className="ml-0.5" />
                  </div>
                  <div className="truncate font-semibold">{displayName(p.location)}</div>
                  <div className="mt-1 text-xs text-muted">
                    {formatTime(p.positionMs / 1000)}
                    {p.durationMs ? ` of ${formatTime(p.durationMs / 1000)}` : ""} · {relativeTime(p.updatedAt)}
                  </div>
                  <div className="mt-3 h-1 overflow-hidden rounded-full bg-surface-3">
                    <div className="accent-gradient h-full" style={{ width: `${pct}%` }} />
                  </div>
                </button>
              );
            })}
          </div>
        ) : (
          <EmptyState icon={Clock} title="Nothing in progress">
            Files you stop part-way through appear here, and resume where you left off.
          </EmptyState>
        )}
      </Section>

      {!libraries.length && (
        <Section title="Your library">
          <EmptyState
            icon={Sparkles}
            title="Build your library"
            action={<Button icon={FolderPlus} variant="primary" onClick={() => navigate("/settings/libraries")}>Add a library</Button>}
          >
            Point Kinora at your movie, TV and music folders. Everything stays on your machine.
          </EmptyState>
        </Section>
      )}

      <Section title="Recently played">
        {history.length ? (
          <ul className="divide-y divide-line overflow-hidden rounded-2xl border border-line bg-surface">
            {history.map((h) => (
              <li key={h.id}>
                <button
                  type="button"
                  onClick={() => void open(h.location)}
                  className="flex w-full items-center gap-4 px-5 py-3 text-left transition-colors hover:bg-surface-2"
                >
                  <History size={16} className="shrink-0 text-faint" />
                  <span className="min-w-0 flex-1">
                    <span className="block truncate text-sm font-medium">{h.title || displayName(h.location)}</span>
                    <span className="block truncate text-xs text-faint">{h.location}</span>
                  </span>
                  <span className="shrink-0 text-xs text-muted">
                    {h.completed ? "Finished" : h.positionMs ? `Stopped at ${formatTime(h.positionMs / 1000)}` : "Played"} · {relativeTime(h.startedAt)}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        ) : (
          <EmptyState icon={History} title="No playback history yet">Open a file to get started.</EmptyState>
        )}
      </Section>
    </>
  );
}
