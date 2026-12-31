import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { backend } from "@/services/backend";
import { Profiles } from "./Profiles";
import { UnlockProfile } from "./UnlockProfile";

const people = [{id:"", name:"", hasPin:true}, {id:"b", name:"Guest", hasPin:false}];
const button = (name:string) => screen.getByRole("button",{name});
function fill(label:string, value:string) { fireEvent.change(screen.getByLabelText(label),{target:{value}}); }

beforeEach(()=>{
  vi.spyOn(backend,"profiles").mockResolvedValue(people);
});
afterEach(()=>{
  vi.restoreAllMocks();
  delete window.__KINORA_TV__;
  delete window.__KINORA_LOCKED__;
});

it("never opens the main view on rejection and keeps leading zeroes", async ()=>{
  const unlock=vi.spyOn(backend,"unlockProfile").mockRejectedValueOnce(new Error("pin_wrong")).mockResolvedValue();
  const openApp=vi.fn();
  const login=render(<UnlockProfile openApp={openApp}/>);
  await screen.findByText("Guest");
  expect(button("Unlock profile")).toBeDisabled();
  fill("Profile PIN","0a023");
  fireEvent.click(button("Unlock profile"));
  expect(await screen.findByRole("alert")).toHaveTextContent("Incorrect PIN");
  expect(unlock).toHaveBeenCalledWith("0023");
  expect(openApp).not.toHaveBeenCalled();
  expect(screen.getByLabelText("Profile PIN")).toHaveValue("");
  fill("Profile PIN","0000");
  fireEvent.click(button("Unlock profile"));
  await waitFor(()=>expect(openApp).toHaveBeenCalledOnce());
  login.unmount();
});

it("offers the existing guest profile without asking for the other viewer's PIN",async ()=>{
  const change=vi.spyOn(backend,"switchProfile").mockResolvedValue();
  const restart=vi.spyOn(backend,"restartApp").mockResolvedValue();
  render(<UnlockProfile openApp={vi.fn()}/>);
  fireEvent.click(await screen.findByText("Guest"));
  await waitFor(()=>expect(restart).toHaveBeenCalledOnce());
  expect(change).toHaveBeenCalledWith("b","");
  expect(screen.queryByText("Create profile")).toBeNull();
});

it("accepts a TV remote without opening a software keyboard", async ()=>{
  window.__KINORA_TV__=true;
  const unlock=vi.spyOn(backend,"unlockProfile").mockResolvedValue();
  render(<UnlockProfile openApp={vi.fn()}/>);
  await screen.findByText("Guest");
  expect(document.querySelector("input")).toBeNull();
  for(const key of ["0","5","3","Delete last digit","6","9","Unlock profile"]) fireEvent.click(button(key));
  await waitFor(()=>expect(unlock).toHaveBeenCalledWith("0569"));
});

it("requires the current PIN and confirmation before replacing it",async ()=>{
  const change=vi.spyOn(backend,"changeProfilePin").mockResolvedValue();
  render(<Profiles/>);
  fireEvent.click(await screen.findByText("Change PIN"));
  fill("New PIN","111111");
  fill("Repeat new PIN","111112");
  expect(button("Save PIN")).toBeDisabled();
  fill("Current PIN","0000");
  fireEvent.click(button("Save PIN"));
  expect(screen.getByRole("alert")).toHaveTextContent("do not match");
  expect(change).not.toHaveBeenCalled();
  fill("Repeat new PIN","111111");
  fireEvent.click(button("Save PIN"));
  await waitFor(()=>expect(change).toHaveBeenCalledWith("0000","111111"));
  await waitFor(()=>expect(screen.queryByLabelText("New PIN")).toBeNull());
  expect(JSON.stringify(localStorage)).not.toContain("111111");
});
