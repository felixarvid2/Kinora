import { createHashRouter, RouterProvider } from "react-router";
import { AppLayout } from "@/layouts/AppLayout";
import { HomePage } from "@/pages/Home";
import { PlayerPage } from "@/pages/Player";
import { MediaServerPage, NetworkBrowserPage, NetworkPage } from "@/pages/Network";
import { SettingsPage } from "@/pages/Settings";
import { RemoteServerPage } from "@/pages/RemoteServer";
import { LibraryPage } from "@/pages/Library";
import { ItemDetailPage } from "@/pages/ItemDetail";
import { SearchPage } from "@/pages/Search";
import { PersonPage } from "@/pages/Person";
import { PluginsPage } from "@/pages/Plugins";
import { DownloadsPage } from "@/pages/Downloads";
import { StreamsPage } from "@/pages/Streams";
import { CollectionDetailPage, CollectionsPage } from "@/pages/Collections";
import { MorePage } from "@/pages/More";
import { PlaylistDetailPage, PlaylistsPage } from "@/pages/Playlists";
import { useSettings } from "@/stores/settings";
import { setLanguage } from "@/i18n";

export const routes = [
  {
    path: "/",
    element: <AppLayout />,
    children: [
      { index: true, element: <HomePage /> },
      { path: "player", element: <PlayerPage /> },
      { path: "movies", element: <LibraryPage section="movies" /> },
      { path: "tv", element: <LibraryPage section="tv" /> },
      { path: "music", element: <LibraryPage section="music" /> },
      { path: "item/:id", element: <ItemDetailPage /> },
      { path: "search", element: <SearchPage /> },
      { path: "person/:id", element: <PersonPage /> },
      { path: "collections", element: <CollectionsPage /> },
      { path: "collections/:id", element: <CollectionDetailPage /> },
      { path: "playlists", element: <PlaylistsPage /> },
      { path: "playlists/:id", element: <PlaylistDetailPage /> },
      { path: "network", element: <NetworkPage /> },
      { path: "network/dlna", element: <MediaServerPage /> },
      { path: "network/:id", element: <NetworkBrowserPage /> },
      { path: "remote/:id", element: <RemoteServerPage /> },
      { path: "downloads", element: <DownloadsPage /> },
      { path: "streams", element: <StreamsPage /> },
      { path: "plugins", element: <PluginsPage /> },
      { path: "more", element: <MorePage /> },
      { path: "settings", element: <SettingsPage /> },
      { path: "settings/:tab", element: <SettingsPage /> },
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
