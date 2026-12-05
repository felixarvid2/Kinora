import { useNavigate } from "react-router";
import { Clapperboard, FolderPlus, Music, Tv } from "lucide-react";
import { Button, EmptyState, PageHeader } from "@/components/ui";
import { useLibraries } from "@/stores/libraries";

export type LibrarySection = "movies" | "tv" | "music";

const META: Record<LibrarySection, { title: string; icon: typeof Tv; kinds: string[]; noun: string }> = {
  movies: { title: "Movies", icon: Clapperboard, kinds: ["movies", "home_videos", "other"], noun: "movie" },
  tv: { title: "TV Shows", icon: Tv, kinds: ["tv", "anime"], noun: "TV" },
  music: { title: "Music", icon: Music, kinds: ["music"], noun: "music" },
};

export function LibraryPage({ section }: { section: LibrarySection }) {
  const meta = META[section];
  const libraries = useLibraries((l) => l.libraries).filter((l) => meta.kinds.includes(l.kind));
  const navigate = useNavigate();
  return (
    <>
      <PageHeader title={meta.title} />
      {libraries.length === 0 && (
        <EmptyState
          icon={meta.icon}
          title={`No ${meta.noun} library yet`}
          action={<Button variant="primary" icon={FolderPlus} onClick={() => navigate("/settings/libraries")}>Add a library</Button>}
        >
          Add a folder with your {meta.noun} files and Kinora will organise it.
        </EmptyState>
      )}
    </>
  );
}
