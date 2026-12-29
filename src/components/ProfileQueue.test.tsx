import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import { afterEach, expect, it, vi } from "vitest";
import { backend } from "@/services/backend";
import { chooseProfile, chooseSync, syncNow } from "@/services/catalogueSync";
import { preferences } from "@/services/seriesTracks";
import { orderedQueue } from "@/services/profileQueue";
import { defaultSettings } from "@/services/mock";
import { useSettings } from "@/stores/settings";
import type { Download, ProfileEntry, StreamActivity } from "@/types/api";
import { ProfileQueue, QueueToggle } from "./ProfileQueue";
import { VersionPicker } from "./VersionPicker";

const server = {id: 4, name: "Home", username: "Ada", url: "https://kinora.test", createdAt: 1, streamMaxHeight: null};
const root = "kinora-stream://v1/org.kinora.open-streams/series/tt1234567";
const location = root + "/1/2";
const activity: StreamActivity = {
  playback: [{ location: root + "/1/1", title: null, watched: true, positionMs: 0, durationMs: null }],
  catalogue: [{ location: root, title: "Night sky", poster: null, year: 2026, episodes: [[1,1],[1,2],[1,3]] }],
};
afterEach(() => {
  chooseSync(server, false);
  vi.restoreAllMocks();
});

it("shows one next unwatched episode, keeps the queue on remount and removes by stable key", async () => {
  vi.spyOn(backend,"streamActivity").mockResolvedValue(activity);
  const show = () => render(<MemoryRouter><ProfileQueue revision={1}/>
    <QueueToggle location={location} guide={activity.catalogue[0]!} /></MemoryRouter>);
  const first = show();
  expect(await screen.findByText("Next from Streams")).toBeInTheDocument();
  expect(screen.getByText("S01E02")).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", {name: "Add to profile queue"}));
  await screen.findByText("Profile queue");
  expect(screen.getAllByText("Night sky")).toHaveLength(1);
  first.unmount();
  show();
  expect(await screen.findByText("Profile queue")).toBeInTheDocument();
  expect(orderedQueue(await backend.profileEntries()).map(q => q.location)).toEqual([location]);
  fireEvent.click(screen.getByText("Remove from profile queue"));
  await waitFor(() => expect(screen.queryByText("Profile queue")).toBeNull());
  expect(await screen.findByText("Next from Streams")).toBeInTheDocument();
});

it("keeps local cuts and downloads separate from the online source", async () => {
  vi.spyOn(backend, "catalogueVersions").mockResolvedValue([
    {fileId: 31, itemId: 9, title: "Regular.mkv", height: 720, durationMs: 3000000},
    {fileId: 32, itemId: 9, title: "Extended.mkv", height: 1080, durationMs: 3600000},
  ]);
  vi.spyOn(backend, "downloads").mockResolvedValue([
    {id: 1, streamLocation: location, title: "Night sky", status: "done"} as Download,
    {id: 2, streamLocation: root + "/1/3", title: "Wrong episode", status: "done"} as Download,
  ]);
  const play = vi.spyOn(backend, "playCatalogueVersion").mockResolvedValue({location, start: 1740});
  render(<MemoryRouter><VersionPicker location={location} title="Night sky" /></MemoryRouter>);
  fireEvent.click(screen.getByRole("button",{name:"Choose version"}));
  await screen.findByText("Regular.mkv");
  expect(screen.getByText("Extended.mkv")).toBeInTheDocument();
  expect(screen.getByRole("button",{name:/Downloaded/})).toBeInTheDocument();
  expect(screen.queryByText("Wrong episode")).toBeNull();
  expect(screen.getByRole("button",{name:"Choose another source"})).toBeEnabled();
  fireEvent.click(screen.getByRole("button",{name:/Extended.mkv/}));
  await waitFor(() => expect(play).toHaveBeenCalledWith(location,32,"Night sky"));
});

it("requires a separate opt-in for language preferences and restores the SDH variant", async () => {
  const values: ProfileEntry[] = [
    {revision: 2, value: {kind:"subtitle", location: root, choice:{language:"sv",forced:false,sdh:true}}},
    {revision: 4, value: {kind:"languages", audio:["en"],subtitles:["sv"],autoSelect:true}},
  ];
  vi.spyOn(backend,"remoteServers").mockResolvedValue([server]);
  vi.spyOn(backend,"syncCatalogue").mockResolvedValue({changed:0, conflicts:[]});
  const profile = vi.spyOn(backend,"syncProfile").mockResolvedValue({changed:2, conflicts:[]});
  vi.spyOn(backend,"profileEntries").mockResolvedValue(values);
  useSettings.setState({settings:defaultSettings()});
  chooseSync(server,true);
  await syncNow();
  expect(profile).not.toHaveBeenCalled();
  chooseProfile(server,true);
  await syncNow();
  expect(profile).toHaveBeenCalledTimes(1);
  expect(preferences(location).subtitle).toMatchObject({language:"sv",sdh:true,forced:false});
  expect(useSettings.getState().settings?.subtitles.languages).toEqual(["sv"]);
  expect(useSettings.getState().settings?.playback.audio_languages).toEqual(["en"]);
});
