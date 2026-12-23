// A page with nothing to show says so and says what to do, in both languages.

import { screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setLanguage, t } from "@/i18n";
import { answerWith, mockCall } from "@/services/mock";
import { matches, patterns, renderApp, resetStores, seed } from "@/test/app";

const DLNA_SERVER = "http://192.168.1.20:8200/rootDesc.xml";

const server = () => mockCall("add_remote_server", { name: "Studio", address: "studio.local:8686", username: "demo", password: "preview" });

/** Keep the rest of a real answer and empty one of its lists. */
async function without(command: string, args: Record<string, unknown>, list: string) {
  const answer = await mockCall<Record<string, unknown>>(command, args);
  answerWith(command, () => ({ ...answer, [list]: [] }));
}

interface Case {
  path: string;
  /** What is there before the page opens. */
  given?: () => Promise<unknown>;
  title: string;
  /** What to do about it (the start of it, up to a placeholder). */
  text: string;
}

const CASES: Case[] = [
  { path: "/", title: "Build your library", text: "Point Kinora at your movie, TV and music folders. Everything stays on your machine." },
  { path: "/", title: "No playback history yet", text: "Open a file to get started." },
  { path: "/", title: "Nothing in progress", text: "Files you stop part-way through appear here, and resume where you left off." },
  { path: "/player", title: "Nothing is playing", text: "Open a file or a stream URL. Kinora plays anything mpv and FFmpeg understand." },
  { path: "/movies", title: "No movie library yet", text: "Add a folder with your movie files and Kinora will organise it." },
  { path: "/tv", title: "No TV library yet", text: "Add a folder with your TV files and Kinora will organise it." },
  { path: "/music", title: "No music library yet", text: "Add a folder with your music files and Kinora will organise it." },
  {
    path: "/movies",
    given: () => mockCall("create_library", { name: "Films", kind: "movies" }),
    title: "This library is empty",
    text: "No playable files were found in its folders.",
  },
  {
    path: "/item/1000",
    given: async () => {
      await seed("tv");
      answerWith("list_items", () => []);
    },
    title: "Nothing here yet",
    text: "Add the files to the library's folder and scan the library.",
  },
  { path: "/search", title: "Search your libraries", text: "Type in the search box at the top of the sidebar." },
  { path: "/search?q=zzzz", title: "Nothing found", text: "No titles or descriptions match “{q}”. Search looks at every library, but not at files that are not in one." },
  {
    path: "/person/101",
    given: async () => {
      await seed("movies");
      await without("person", { id: 101 }, "credits");
    },
    title: "Nothing here yet",
    text: "Nothing in your libraries credits this person any more.",
  },
  { path: "/collections", title: "No collections yet", text: "Group films into a series, gather comfort shows, or create a smart collection such as “unwatched dramas from the nineties”." },
  {
    path: "/collections/1",
    given: () => mockCall("create_collection", { name: "C", filter: null }),
    title: "This collection is empty",
    text: "Open a movie, show or album and use “Add to playlist or collection”.",
  },
  { path: "/playlists", title: "No playlists yet", text: "A playlist can mix episodes, films, tracks and files outside your library. Smart playlists fill themselves from rules, like “the 50 most recently added tracks”." },
  {
    path: "/playlists/1",
    given: () => mockCall("create_playlist", { name: "P", rules: null }),
    title: "This playlist is empty",
    text: "Add episodes, films, albums or tracks from their pages, or add a file with the + button.",
  },
  { path: "/network", title: "No network locations yet", text: "Add a shared folder from a NAS or another computer (SMB 2/3), or a WebDAV folder (NAS web folders, Nextcloud). Kinora connects to it directly, without mounting it, and keeps the password in your system keychain." },
  { path: "/network", title: "Not signed in to any Kinora server", text: "Sign in to a Kinora media server ({command}) on another computer to browse its libraries and play from it here. Where you stop is saved on the server, so any device can continue." },
  {
    path: "/network",
    given: async () => answerWith("media_servers", () => []),
    title: "No media servers found",
    text: "DLNA/UPnP media servers (a NAS media server, minidlna, Gerbera, or the DLNA option of Plex or Jellyfin) on your local network show up here. If yours is missing, check that it is running and that your firewall allows UPnP discovery (UDP port 1900).",
  },
  {
    path: "/network/1",
    given: async () => {
      await mockCall("add_network_source", { name: "NAS", uri: "smb://nas.local/media", username: "demo", password: "preview" });
      await without("browse_network", { id: 1, path: "" }, "entries");
    },
    title: "This folder is empty",
    text: "Put videos or music in it and open it again, or choose another folder above.",
  },
  {
    path: `/network/dlna?server=${encodeURIComponent(DLNA_SERVER)}`,
    given: () => without("browse_media_server", { location: DLNA_SERVER, id: "0" }, "entries"),
    title: "This folder is empty",
    text: "Put videos or music in it and open it again, or choose another folder above.",
  },
  {
    path: "/remote/1",
    given: async () => {
      await server();
      answerWith("remote_libraries", () => []);
    },
    title: "This server has no libraries yet",
    text: "Add one on the computer that runs the server, in Kinora or with {command}.",
  },
  {
    path: "/remote/1",
    given: async () => {
      await server();
      await without("remote_items", { id: 1, query: {} }, "items");
    },
    title: "Nothing here yet",
    text: "Add files to this library on the server and scan it there.",
  },
  {
    path: "/remote/1?q=zzzz",
    given: server,
    title: "Nothing found",
    text: "No title on this server matches. Try another word.",
  },
  { path: "/downloads", title: "No downloads yet", text: "Open a film or episode on one of your Kinora servers (Network → Kinora servers) and choose Download to keep a copy on this computer. Copies play without the server; where you stop is sent to the server when it can be reached." },
  {
    path: "/streams",
    given: async () => {
      const json = (body: unknown) => new Response(JSON.stringify(body), { status: 200, headers: { "content-type": "application/json" } });
      vi.stubGlobal("fetch", vi.fn(async (input: RequestInfo | URL) => {
        const url = String(input);
        if (url.endsWith("/manifest.json")) {
          return json({
            id: "org.kinora.open-streams",
            name: "Open Streams",
            version: "0.1.0",
            types: ["movie"],
            resources: ["catalog"],
            catalogs: [{ type: "movie", id: "open-streams", name: "Open Streams" }],
          });
        }
        return json({ metas: [] });
      }));
    },
    title: "No films in the catalog",
    text: "The add-on's catalog is empty right now.",
  },
  { path: "/plugins", title: "No plugins installed", text: "You see what it asks for before anything is installed." },
  { path: "/settings/libraries", title: "No libraries yet", text: "Add a library and choose the folders it should contain." },
];

beforeEach(resetStores);
afterEach(() => {
  setLanguage("en");
  vi.unstubAllGlobals();
});

describe("a page with nothing to show", () => {
  it("is tested for every address the app has", () => {
    // Every settings tab but Libraries always has something to show.
    const untested = patterns.filter((p) => p !== "/more" && p !== "/settings" && !CASES.some((c) => matches(p, c.path)));
    expect(untested).toEqual([]);
  });

  for (const language of ["en", "sv"] as const) {
    it.each(CASES)(`says what to do (${language}): $path, $title`, async ({ path, given, title, text }) => {
      await given?.();
      setLanguage(language);
      renderApp(path);
      const main = screen.getByRole("main");
      const heading = await within(main).findByRole("heading", { name: t(title) });
      const shown = () => heading.parentElement!.textContent!.replace(/\s+/g, " ");
      const parts = t(text).split(/\{\w+\}/);
      await waitFor(() => parts.forEach((part) => expect(shown()).toContain(part)));
      if (language === "sv") {
        expect(t(title)).not.toBe(title);
        expect(t(text)).not.toBe(text);
      }
    });
  }
});
