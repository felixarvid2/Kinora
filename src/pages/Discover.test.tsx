import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes, useNavigate } from "react-router";
import { afterEach, expect, it, vi } from "vitest";
import { backend } from "@/services/backend";
import * as discover from "@/services/discover";
import { DiscoverPage } from "./Discover";

function Player() {
  const navigate = useNavigate();
  return <button onClick={()=>navigate(-1)}>Return</button>;
}

afterEach(() => {
  delete window.__KINORA_TV__;
  localStorage.clear();
  vi.restoreAllMocks();
});

it("keeps TV search inactive, plays the matching version and restores card, filter and viewport", async () => {
  window.__KINORA_TV__ = true;
  const user = userEvent.setup();
  const version = {key:"a",title:"Episode",audio:["sv"],source:{kind:"local",item:1,file:2}} as const;
  vi.spyOn(discover,"collect").mockResolvedValue({failed:false,more:false,rows:[
    {...version,audio:["en"],text:["sv"],source:{kind:"local",item:1,file:1}},
    {...version,audio:["sv"]},
  ]});
  const play = vi.spyOn(backend,"playVersion").mockResolvedValue({location:"a",start:0});
  render(<MemoryRouter initialEntries={["/discover"]}><main>
    <Routes>
      <Route path="/discover" element={<DiscoverPage/>}/>
      <Route path="/player" element={<Player/>}/>
    </Routes>
  </main></MemoryRouter>);
  (await screen.findByRole("button",{name:"Search"})).focus();
  expect(screen.queryByRole("textbox")).toBeNull();
  screen.getByRole("button",{name:"Swedish audio"}).focus();
  await user.keyboard("{Enter}");
  await user.click(screen.getByText("Save filter"));
  const card = screen.getByText("Episode").closest("button")!;
  const main = screen.getByRole("main");
  vi.spyOn(card,"getBoundingClientRect").mockReturnValue({top:120} as DOMRect);
  card.focus();
  await user.keyboard("{Enter}");
  const choice = screen.getByRole("button",{name:/Play · Library/});
  expect(choice).toHaveFocus();
  await user.keyboard("{Enter}");
  expect(play).toHaveBeenCalledExactlyOnceWith(1,2,true);
  main.scrollTop = 500;
  fireEvent.click(await screen.findByText("Return"));
  await waitFor(()=>expect(screen.getByText("Episode").closest("button")).toHaveFocus());
  expect(main.scrollTop).toBe(380);
  expect(screen.getByText("Remove saved filter")).toBeInTheDocument();
});
