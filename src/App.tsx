import { lazy, Suspense, type ReactElement } from "react";
import { createHashRouter, RouterProvider } from "react-router";
import { AppLayout } from "@/layouts/AppLayout";
import { HomePage } from "@/pages/Home";
import { SearchPage } from "@/pages/Search";
import { MorePage } from "@/pages/More";
import { useSettings } from "@/stores/settings";
import { setLanguage } from "@/i18n";

// Keep tab changes and the phone's Back stack synchronous. Only the
// contents of a tab suspend while its code loads on the first visit.
const DiscoverPage = lazy(async () => ({ default: (await import("@/pages/Discover")).DiscoverPage }));
const LibraryPage = lazy(async () => ({ default: (await import("@/pages/Library")).LibraryPage }));
const StreamsPage = lazy(async () => ({ default: (await import("@/pages/Streams")).StreamsPage }));
const PlayerPage = lazy(async () => ({ default: (await import("@/pages/Player")).PlayerPage }));
function tab(page: ReactElement) {
  return <Suspense fallback={<div className="h-1 w-full animate-pulse bg-accent" role="progressbar" />}>{page}</Suspense>;
}

export const routes = [
  {
    path: "/",
    element: <AppLayout />,
    hydrateFallbackElement: <div className="h-1 w-full animate-pulse bg-accent" role="progressbar" />,
    children: [
      { index: true, element: <HomePage /> },
      { path: "player", element: tab(<PlayerPage />) },
      { path: "movies", element: tab(<LibraryPage section="movies" />) },
      { path: "tv", element: tab(<LibraryPage section="tv" />) },
      { path: "music", element: tab(<LibraryPage section="music" />) },
      { path: "item/:id", lazy: async () => ({ Component: (await import("@/pages/ItemDetail")).ItemDetailPage }) },
      { path: "discover", element: tab(<DiscoverPage />) },
      { path: "search", element: <SearchPage /> },
      { path: "person/:id", lazy: async () => ({ Component: (await import("@/pages/Person")).PersonPage }) },
      { path: "collections", lazy: async () => ({ Component: (await import("@/pages/Collections")).CollectionsPage }) },
      { path: "collections/:id", lazy: async () => ({ Component: (await import("@/pages/Collections")).CollectionDetailPage }) },
      { path: "playlists", lazy: async () => ({ Component: (await import("@/pages/Playlists")).PlaylistsPage }) },
      { path: "playlists/:id", lazy: async () => ({ Component: (await import("@/pages/Playlists")).PlaylistDetailPage }) },
      { path: "network", lazy: async () => ({ Component: (await import("@/pages/Network")).NetworkPage }) },
      { path: "network/dlna", lazy: async () => ({ Component: (await import("@/pages/Network")).MediaServerPage }) },
      { path: "network/:id", lazy: async () => ({ Component: (await import("@/pages/Network")).NetworkBrowserPage }) },
      { path: "remote/:id", lazy: async () => ({ Component: (await import("@/pages/RemoteServer")).RemoteServerPage }) },
      { path: "downloads", lazy: async () => ({ Component: (await import("@/pages/Downloads")).DownloadsPage }) },
      { path: "streams", element: tab(<StreamsPage />) },
      { path: "plugins", lazy: async () => ({ Component: (await import("@/pages/Plugins")).PluginsPage }) },
      { path: "more", element: <MorePage /> },
      { path: "settings", lazy: async () => ({ Component: (await import("@/pages/Settings")).SettingsPage }) },
      { path: "settings/:tab", lazy: async () => ({ Component: (await import("@/pages/Settings")).SettingsPage }) },
    ],
  },
];

// Hash routing: the app is served from a custom protocol with no server-side
// fallback, so path routes would 404 on reload.
const router = createHashRouter(routes);

export function App() {
  // Everything is drawn again in the new language when it changes.
  const lang = useSettings((s) => s.settings?.interface.language ?? "en");
  setLanguage(lang);
  return <RouterProvider key={lang} router={router} />;
}
