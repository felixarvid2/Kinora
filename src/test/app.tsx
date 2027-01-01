// Renders the app at an address, with its real routes and layout, against the
// mock backend.

import { act, render } from "@testing-library/react";
import { vi } from "vitest";
import { createMemoryRouter, RouterProvider } from "react-router";
import { routes } from "@/App";
import { mockCall } from "@/services/mock";
import { populate } from "@/services/mockLibrary";
import { useLibraries } from "@/stores/libraries";
import { usePlayer } from "@/stores/player";
import { useScans } from "@/stores/scans";
import { useSettings } from "@/stores/settings";
import type { Library, LibraryKind } from "@/types/api";

/** The stores as they are when the app has just started. */
export function resetStores() {
  useLibraries.setState({ libraries: [], loaded: false, error: null });
  usePlayer.setState({ castError: null, castReturn: undefined, castRoute: undefined, castQuality: undefined, playingCloudKey: undefined, cloudFailure: undefined, episode: null, upcoming: null, snapshot: null, queue: null, error: null });
  useScans.setState({ running: {}, lastReport: {}, revision: 0 });
  useSettings.setState({ settings: null, error: null });
}

export function renderApp(path: string) {
  const router = createMemoryRouter(routes, { initialEntries: [path] });
  return render(<RouterProvider router={router} />);
}

/** Flush code-split tabs before querying their controls on a cold first visit. */
export async function settleRoute() {
  await act(async () => { await vi.dynamicImportSettled(); });
}

/** A library with the sample items a scan would have added. */
export async function seed(kind: LibraryKind): Promise<Library> {
  const library = await mockCall<Library>("create_library", { name: `Test ${kind}`, kind });
  populate(library.id, kind);
  return library;
}

/** Every address pattern the app has, e.g. `/person/:id`. */
export const patterns: string[] = routes[0]!.children.map((r) => ("path" in r && r.path ? `/${r.path}` : "/"));

export const matches = (pattern: string, path: string): boolean =>
  new RegExp(`^${pattern.replace(/:\w+/g, "[^/]+")}$`).test(path.split("?")[0]!);
