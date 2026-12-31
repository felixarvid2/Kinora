import { afterEach, describe, expect, it, vi } from "vitest";
import { backend } from "./backend";
import { defaultSettings } from "./mock";
import { homeRows, items, populate, reset } from "./mockLibrary";
import { cardId, combineCards, linkForMedia, mediaCards, recommendations, trendingCards, type HomeCard } from "./homeContent";
import { changeHomeSection, homeLayout } from "./homeLayout";
import type { RemoteServer } from "@/types/api";

const server: RemoteServer = { id: 2, name: "Den", url: "https://server.example", username: "A", createdAt: 0, streamMaxHeight: null };
afterEach(() => { reset(); vi.restoreAllMocks(); });

describe("Home", () => {
  it("preserves privacy switches and unknown layout entries on upgrade", () => {
    const settings = defaultSettings().interface;
    settings.home_sections = ["future", "recently_added_movies"];
    const { visible } = homeLayout(settings);
    for (const key of ["featured", "continue_watching", "next_up", "recently_watched", "profile_queue", "recommendations"] as const)
      expect(visible.has(key)).toBe(false);
    changeHomeSection(settings, "next_up", true);
    changeHomeSection(settings, "next_up", "up");
    changeHomeSection(settings, "next_up", false);
    expect(settings.home_sections).toContain("future");
    expect(settings.home_sections).not.toContain("next_up");
    expect(homeLayout(settings).order[1]).toBe("next_up");
    changeHomeSection(settings, "next_up", true);
    expect(homeLayout(settings).order[1]).toBe("next_up");
    expect(homeLayout({ home_sections: [] }).visible.size).toBe(0);
    expect(homeLayout({ home_sections: [], home_order: ["toString", "next_up", "next_up"] }).order[0]).toBe("next_up");
  });

  it("joins one card across three sources while preserving cuts, unknown years and remakes", () => {
    populate(1, "movies");
    const film = items[0]!;
    const local = mediaCards([film]);
    const remote = mediaCards([{ ...film, title: "  HARBOUR   lights  " }], server);
    const stream: HomeCard = { kind: "stream", stream: {
      title: film.title, year: film.year, poster: null, location: "kinora-stream://v1/demo/movie/tt1122334",
    } };
    expect(combineCards(local, remote, [stream, stream])).toEqual(local);
    expect(combineCards(mediaCards([{ ...film, missing: true }]), remote)).toEqual(remote);
    const others = mediaCards([{ ...film, id: 8, year: 1974 }, { ...film, id: 9, year: null }], server);
    expect(combineCards(local, remote, others)).toHaveLength(3);
    const cuts = mediaCards([film, { ...film, id: 77 }]);
    expect(combineCards(cuts, remote)).toHaveLength(3);
    expect(linkForMedia(film, server)).toBe("/remote/2?library=1&item=" + film.id);
    expect(cardId(local[0]!)).not.toBe(cardId(remote[0]!));
  });

  it("distinguishes episodes of the same show and keeps the original server route", () => {
    populate(1, "tv");
    const series = items[0]!;
    const episode = { ...items[2]!, year: 2020 };
    const next = { ...episode, episodeNumber: 2 };
    expect(combineCards(mediaCards([episode]), mediaCards([next], server))).toHaveLength(2);
    const query = new URL(linkForMedia(series, server), "https://example.test").searchParams;
    expect(JSON.parse(query.get("trail")!)).toEqual([[series.id + ":show", series.title]]);
  });

  it("only uses the viewer's local library for recommendations", async () => {
    populate(1, "movies");
    const network = vi.spyOn(backend, "remoteItems");
    items[0]!.favorite = true;
    items[2]!.missing = true;
    const selected = await recommendations(homeRows());
    expect(selected.length).toBeGreaterThan(0);
    expect(selected.every(row => !row.favorite && !row.watched && !row.positionMs && !row.missing)).toBe(true);
    expect(network).not.toHaveBeenCalled();
  });

  it("does not execute an unrelated stream provider on Home", async () => {
    vi.spyOn(backend, "streamPlugins").mockResolvedValue([{ id: "org.example.private", name: "Private", version: "1", description: "" }]);
    expect(await trendingCards()).toEqual([]);
  });
});
