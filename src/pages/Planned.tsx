import { Puzzle } from "lucide-react";
import { PageHeader, PhaseNotice } from "@/components/ui";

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
