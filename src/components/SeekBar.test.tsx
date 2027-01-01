import { render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { backend } from "@/services/backend";
import { usePlayer } from "@/stores/player";
import type { PlaybackSnapshot } from "@/types/api";
import { SeekBar } from "./SeekBar";

afterEach(() => {
  usePlayer.setState({snapshot:null});
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("samples only the final remote target and releases the temporary image without seeking again",async () => {
  usePlayer.setState({snapshot:{location:"movie"} as PlaybackSnapshot});
  const release = vi.fn();
  vi.stubGlobal("URL",{createObjectURL:()=>"blob:preview",revokeObjectURL:release});
  const sample = vi.spyOn(backend,"playbackSample").mockResolvedValue(new ArrayBuffer(16));
  const seek = vi.fn();
  const bar = (preview:number|null) => <SeekBar position={60} duration={600} preview={preview} onSeek={seek}/>;
  const view = render(bar(70));
  view.rerender(bar(80));
  expect(screen.getByText("1:20")).toBeInTheDocument();
  await waitFor(()=>expect(view.container.querySelector("img")).toHaveAttribute("src","blob:preview"));
  expect(sample).toHaveBeenCalledExactlyOnceWith("movie",{kind:"seek",seconds:80});
  view.rerender(bar(null));
  expect(release).toHaveBeenCalledWith("blob:preview");
  expect(seek).not.toHaveBeenCalled();
});
