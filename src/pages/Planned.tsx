import { Download, Puzzle } from "lucide-react";
import { PageHeader, PhaseNotice } from "@/components/ui";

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
