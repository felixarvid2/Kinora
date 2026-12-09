import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router";
import { beforeEach, describe, expect, it } from "vitest";
import { mockCall, resetMock } from "@/services/mock";
import type { ItemSummary, SearchResults } from "@/types/api";
import { SearchPage } from "./Search";

/** Ten movie libraries; about forty films match the test queries. */
async function tenLibraries() {
  for (let n = 0; n < 10; n++) {
    const library = await mockCall<{ id: number }>("create_library", {
      name: `Films ${n}`,
      kind: "movies",
    });
    await mockCall("add_library_folder", { libraryId: library.id, path: `/media/${n}` });
  }
}

function renderSearch(q: string) {
  return render(
    <MemoryRouter initialEntries={[`/search?q=${encodeURIComponent(q)}`]}>
      <Routes>
        <Route path="/search" element={<SearchPage />} />
      </Routes>
    </MemoryRouter>,
  );
}

const cards = () => screen.getAllByRole("link");

describe("search results", () => {
  beforeEach(async () => {
    resetMock();
    await tenLibraries();
  });

  it("pages each kind in the mock and counts every match", async () => {
    const all = await mockCall<SearchResults>("search_page", {
      query: { text: "l", limit: 200 },
    });
    const total = all.counts[0]!.total;
    expect(total).toBeGreaterThan(24);
    expect(all.items).toHaveLength(total);

    // Walking the pages lists every match once, and each page counts them all.
    const ids: number[] = [];
    for (let offset = 0; ; offset += 24) {
      const page = await mockCall<SearchResults>("search_page", {
        query: { text: "l", limit: 24, offset },
      });
      expect(page.counts).toEqual([{ kind: "movie", total }]);
      expect(page.items.length).toBeLessThanOrEqual(24);
      if (!page.items.length) break;
      ids.push(...page.items.map((i) => i.id));
    }
    expect(ids).toHaveLength(total);
    expect(new Set(ids).size).toBe(total);

    const seasons = await mockCall<SearchResults>("search_page", {
      query: { text: "l", kinds: ["season"] },
    });
    expect(seasons).toEqual({ items: [], counts: [] });
  });

  it("shows Show more per group and loads the next page", async () => {
    const all = await mockCall<SearchResults>("search_page", {
      query: { text: "l", limit: 200 },
    });
    const total = all.counts[0]!.total;
    renderSearch("l");
    await screen.findByText("Results for “l”");
    await waitFor(() => expect(cards()).toHaveLength(24));
    expect(screen.getByText(`${total} matches across your libraries`)).toBeInTheDocument();

    await userEvent.click(screen.getByRole("button", { name: "Show more" }));
    await waitFor(() => expect(cards()).toHaveLength(total));
    expect(screen.queryByRole("button", { name: "Show more" })).not.toBeInTheDocument();
    expect(screen.getByText(`${total} matches across your libraries`)).toBeInTheDocument();
  });

  it("searches only the kinds asked for", async () => {
    const tv = await mockCall<{ id: number }>("create_library", { name: "TV", kind: "tv" });
    await mockCall("add_library_folder", { libraryId: tv.id, path: "/tv" });
    const found = await mockCall<SearchResults>("search_page", {
      query: { text: "lights", kinds: ["show"] },
    });
    expect(found.counts).toEqual([{ kind: "show", total: 1 }]);
    expect(found.items.map((i: ItemSummary) => i.title)).toEqual(["Northern Lights"]);
  });
});
