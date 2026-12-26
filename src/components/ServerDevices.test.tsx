import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { backend } from "@/services/backend";
import { ServerDevices } from "./ServerDevices";
import { AddServerDialog } from "@/pages/RemoteServer";
import { Profiles } from "./Profiles";

const server = {id: 4, name: "Studio", username: "Ada", url: "https://kinora.test", createdAt: 1, streamMaxHeight: null};
afterEach(() => { vi.restoreAllMocks(); });

it("cancels the QR invitation when the dialog is dismissed", async () => {
  vi.spyOn(backend,"serverDevices").mockResolvedValue([[2,"TV",20]]);
  vi.spyOn(backend,"deviceInvite").mockResolvedValue({code:"abcde12345abcde12345"});
  const cancel = vi.spyOn(backend,"cancelInvite").mockResolvedValue();
  const dialog = render(<ServerDevices server={server} close={() => {}} />);
  fireEvent.click(await screen.findByText("Pair a device"));
  await screen.findByText("abcde12345abcde12345");
  expect(dialog.container.querySelector("svg[height='180']")).toBeTruthy();
  dialog.unmount();
  expect(cancel).toHaveBeenCalledWith(server.id);
});

it("revokes an invitation that arrives after closing the dialog", async () => {
  vi.spyOn(backend, "serverDevices").mockResolvedValue([]);
  let resolve!: (value: {code: string}) => void;
  vi.spyOn(backend, "deviceInvite").mockImplementation(() => new Promise(done => { resolve = done; }));
  const cancel = vi.spyOn(backend, "cancelInvite").mockResolvedValue();
  const dialog = render(<ServerDevices server={server} close={() => {}} />);
  fireEvent.click(await screen.findByText("Pair a device"));
  dialog.unmount();
  resolve({ code: "abcde12345abcde12345" });
  await waitFor(() => expect(cancel).toHaveBeenCalledWith(server.id));
});

it("uses the chosen server and the code without a password", async () => {
  const pair = vi.spyOn(backend,"pairServer").mockResolvedValue(server);
  const added = vi.fn();
  render(<AddServerDialog open onClose={() => {}} onAdded={added} />);
  fireEvent.change(screen.getByLabelText("Server address"), {target:{value:server.url}});
  fireEvent.click(screen.getByText("Use pairing code"));
  fireEvent.change(screen.getByLabelText("Pairing code"), {target:{value:"abcde12345abcde12345"}});
  fireEvent.click(screen.getByText("Sign in"));
  await waitFor(() => expect(added).toHaveBeenCalledWith(server));
  expect(pair).toHaveBeenCalledWith(server.url,"","abcde12345abcde12345");
});

it("only restarts after committing the profile switch", async () => {
  vi.spyOn(backend,"profiles").mockResolvedValue([{id:"",name:""},{id:"guest",name:"Guest"}]);
  const change = vi.spyOn(backend,"switchProfile").mockResolvedValue();
  const restart = vi.spyOn(backend,"restartApp").mockResolvedValue();
  render(<Profiles />);
  await screen.findByText("Guest");
  fireEvent.change(screen.getByRole("combobox"),{target:{value:"guest"}});
  fireEvent.click(screen.getByText("Switch and restart"));
  await waitFor(() => expect(restart).toHaveBeenCalledOnce());
  expect(change).toHaveBeenCalledWith("guest","");
});
