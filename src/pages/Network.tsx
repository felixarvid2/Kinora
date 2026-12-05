import { useEffect, useState } from "react";
import { useNavigate } from "react-router";
import { Globe, Link2, Play, Server } from "lucide-react";
import { Button, Card, PageHeader, PhaseNotice, Section, TextInput } from "@/components/ui";
import { backend } from "@/services/backend";
import { usePlayer } from "@/stores/player";
import { relativeTime } from "@/lib/format";
import type { HistoryEntry } from "@/types/api";

const PROTOCOLS = ["http://", "https://", "rtsp://", "rtmp://", "ftp://", "smb://", "udp://"];

export function isStreamUrl(value: string): boolean {
  return /^[a-z][a-z0-9+.-]+:\/\/./i.test(value.trim());
}

export function NetworkPage() {
  const [url, setUrl] = useState("");
  const [recent, setRecent] = useState<HistoryEntry[]>([]);
  const open = usePlayer((p) => p.open);
  const navigate = useNavigate();

  useEffect(() => {
    void backend
      .playbackHistory(200)
      .then((h) => {
        const seen = new Set<string>();
        setRecent(h.filter((e) => isStreamUrl(e.location) && !seen.has(e.location) && seen.add(e.location)).slice(0, 10));
      })
      .catch(() => undefined);
  }, []);

  const play = async (location: string) => {
    if (await open(location)) navigate("/player");
  };

  return (
    <>
      <PageHeader title="Network" subtitle="Stream from a URL without downloading the whole file first." />
      <Section title="Open a stream">
        <Card>
          <form
            className="flex gap-3"
            onSubmit={(e) => {
              e.preventDefault();
              if (isStreamUrl(url)) void play(url.trim());
            }}
          >
            <div className="relative flex-1">
              <Link2 size={16} className="absolute top-1/2 left-3 -translate-y-1/2 text-faint" />
              <TextInput
                aria-label="Stream URL"
                value={url}
                onChange={(e) => setUrl(e.target.value)}
                placeholder="https://example.com/stream.m3u8"
                className="h-11 w-full pl-9"
                autoFocus
              />
            </div>
            <Button type="submit" variant="primary" icon={Play} className="h-11" disabled={!isStreamUrl(url)}>
              Play
            </Button>
          </form>
          <p className="mt-3 text-xs leading-relaxed text-muted">
            Plays HTTP(S) files, HLS (.m3u8) and MPEG-DASH (.mpd) streams, RTSP/RTMP cameras and FTP through mpv and FFmpeg.
            Supported prefixes: {PROTOCOLS.join(" ")}. SMB URLs need an FFmpeg built with libsmbclient; native SMB browsing
            comes in phase 5.
          </p>
        </Card>
      </Section>

      {recent.length > 0 && (
        <Section title="Recent streams">
          <ul className="divide-y divide-line overflow-hidden rounded-2xl border border-line bg-surface">
            {recent.map((r) => (
              <li key={r.id}>
                <button type="button" onClick={() => void play(r.location)} className="flex w-full items-center gap-4 px-5 py-3 text-left hover:bg-surface-2">
                  <Globe size={16} className="shrink-0 text-faint" />
                  <span className="min-w-0 flex-1 truncate text-sm">{r.title || r.location}</span>
                  <span className="shrink-0 text-xs text-muted">{relativeTime(r.startedAt)}</span>
                </button>
              </li>
            ))}
          </ul>
        </Section>
      )}

      <Section title="Network shares">
        <PhaseNotice icon={Server} title="Browse SMB, NFS and NAS shares" phase={5}>
          Saved network locations, share browsing and network libraries are built on the <code>network_sources</code> table
          and a <code>MediaSource</code> interface, so remote folders can be scanned like local ones.
        </PhaseNotice>
      </Section>
    </>
  );
}
