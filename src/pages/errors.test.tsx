// When what a page needs cannot be loaded, the page says why and offers to
// try again, and trying again works. (Vitest itself fails on an error nobody
// caught.)

import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { setLanguage, t } from "@/i18n";
import { answerWith, mockCall } from "@/services/mock";
import { matches, patterns, renderApp, resetStores, seed, settleRoute } from "@/test/app";

const DLNA = "/network/dlna?server=" + encodeURIComponent("http://192.168.1.20:8200/rootDesc.xml");

/** [address, the command that fails] for every page and what it loads first. */
const CASES: [string, string][] = [
  ["/", "home_rows"],
  ["/", "continue_watching"],
  ["/", "playback_history"],
  ["/", "list_libraries"],
  ["/discover", "list_items"],
  ["/player", "player_state"],
  ["/movies", "list_libraries"],
  ["/movies", "list_items"],
  ["/tv", "list_items"],
  ["/music", "count_items"],
  ["/item/1000", "item_detail"],
  ["/search?q=harbour", "search_page"],
  ["/person/101", "person"],
  ["/collections", "list_collections"],
  ["/collections/1", "collection"],
  ["/playlists", "list_playlists"],
  ["/playlists/2", "playlist"],
  ["/network", "network_sources"],
  ["/network", "remote_servers"],
  ["/network", "media_servers"],
  [DLNA, "browse_media_server"],
  ["/network/1", "browse_network"],
  ["/remote/1", "remote_libraries"],
  ["/remote/1", "remote_items"],
  ["/downloads", "downloads"],
  ["/plugins", "list_plugins"],
  ["/settings", "get_settings"],
  ["/settings/libraries", "list_libraries"],
  ["/settings/data", "app_info"],
  ["/settings/about", "app_info"],
];

beforeEach(async () => {
  resetStores();
  for (const kind of ["movies", "tv", "music"] as const) await seed(kind);
  await mockCall("create_collection", { name: "Comfort films", filter: null });
  await mockCall("create_playlist", { name: "Sunday", rules: null });
  await mockCall("add_network_source", { name: "NAS", uri: "smb://nas.local/media", username: "demo", password: "preview" });
  await mockCall("add_remote_server", { name: "Studio", address: "studio.local:8686", username: "demo", password: "preview" });
});
afterEach(() => setLanguage("en"));

describe("a page that cannot be loaded", () => {
  it("is tested for every address the app has", () => {
    // Streams talks to an HTTP add-on rather than a Tauri command; its offline
    // and retry states are covered in Streams.test.tsx.
    const untested = patterns.filter((p) => p !== "/more" && p !== "/streams" && !CASES.some(([path]) => matches(p, path)));
    // The player page and the settings tabs are in the list by address.
    expect(untested).toEqual([]);
  });

  for (const language of ["en", "sv"] as const) {
    it.each(CASES)(`says why and can try again (${language}): %s, %s`, async (path, command) => {
      setLanguage(language);
      answerWith(command, () => {
        throw { kind: "internal", message: "the disk is on fire" };
      });
      renderApp(path);
      await settleRoute();
      const main = await screen.findByRole("main");
      const text = await within(main).findByText("the disk is on fire");
      const box = text.closest("div.rounded-2xl") as HTMLElement;
      const retry = within(box).getByRole("button", { name: t("Try again") });
      expect(main.querySelectorAll("h1")).toHaveLength(1);

      // Still failing: the message stays.
      await userEvent.click(retry);
      await within(main).findByText("the disk is on fire");

      answerWith(command, null);
      await userEvent.click(within(main).getByRole("button", { name: t("Try again") }));
      await waitFor(() => expect(within(main).queryByText("the disk is on fire")).not.toBeInTheDocument());
      expect(within(main).queryByRole("button", { name: t("Try again") })).not.toBeInTheDocument();
      expect(main.querySelectorAll("h1")).toHaveLength(1);
    });
  }
});
