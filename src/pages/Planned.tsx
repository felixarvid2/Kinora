import { Download, FolderHeart, ListMusic, Puzzle } from "lucide-react";
import { PageHeader, PhaseNotice } from "@/components/ui";

export function CollectionsPage() {
  return (
    <>
      <PageHeader title="Collections" subtitle="Movie sets, smart collections and your own groupings." />
      <PhaseNotice icon={FolderHeart} title="Collections" phase={4}>
        Manual collections, provider collections (film series) and smart collections that filter by genre, year, rating,
        watched state and resolution. The database tables already exist.
      </PhaseNotice>
    </>
  );
}

export function PlaylistsPage() {
  return (
    <>
      <PageHeader title="Playlists" subtitle="Queues for an evening, a party or a long drive." />
      <PhaseNotice icon={ListMusic} title="Playlists" phase={4}>
        Standard and smart playlists that mix library items with loose files and URLs, plus Favorites and Watch later.
      </PhaseNotice>
    </>
  );
}

export function DownloadsPage() {
  return (
    <>
      <PageHeader title="Downloads" subtitle="Offline copies and transcodes." />
      <PhaseNotice icon={Download} title="Downloads" phase={6}>
        Downloading from your own Kinora server for offline viewing, and transcoding for other devices, arrive with the
        media server.
      </PhaseNotice>
    </>
  );
}

export function PluginsPage() {
  return (
    <>
      <PageHeader title="Plugins" subtitle="Extend Kinora without changing its core." />
      <PhaseNotice icon={Puzzle} title="Plugins" phase={7}>
        Sandboxed WebAssembly plugins for metadata, subtitles and media sources, with manifests and explicit permissions.
        No plugin gets filesystem or network access you have not granted.
      </PhaseNotice>
    </>
  );
}
