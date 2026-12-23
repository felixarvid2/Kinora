import { fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import { afterEach, describe, expect, it, vi } from "vitest";

import { PluginsPage } from "./Plugins";
import { backend } from "@/services/backend";
import type { PluginKind } from "@/types/api";

vi.mock("@/services/backend", async (original) => ({
  ...(await original<typeof import("@/services/backend")>()),
  pickFolder: () => Promise.resolve("/plugins/example"),
}));

afterEach(() => vi.restoreAllMocks());

async function offer(kind: PluginKind) {
  vi.spyOn(backend, "inspectPlugin").mockResolvedValue({
    path: "/plugins/example",
    manifest: {
      id: "org.example.plugin",
      name: "Example",
      version: "1.0.0",
      description: "",
      author: "",
      api: "0.1",
      kind,
      component: "plugin",
      permissions: { network: ["*"] },
    },
    requested: ["network:*"],
    installedVersion: null,
  } as Awaited<ReturnType<typeof backend.inspectPlugin>>);
  render(
    <MemoryRouter>
      <PluginsPage />
    </MemoryRouter>,
  );
  fireEvent.click((await screen.findAllByRole("button", { name: "Install plugin…" }))[0]!);
  await screen.findByText("Send requests to any site");
}

describe("installing a plugin", () => {
  it("says that a stream plugin is not in a sandbox", async () => {
    await offer("stream-provider");
    expect(screen.getByRole("note", { hidden: true })).toHaveTextContent(/not in a sandbox: it can do what Kinora can, also with your files/);
    expect(screen.queryByText(/never get access to your files/)).toBeNull();
  });

  it("promises no access to files for a sandboxed one", async () => {
    await offer("metadata-provider");
    expect(screen.getByText(/never get access to your files/)).toBeInTheDocument();
    expect(screen.queryByRole("note", { hidden: true })).toBeNull();
  });
});
