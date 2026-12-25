import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it } from "vitest";
import { renderApp, resetStores } from "@/test/app";
import { backend } from "@/services/backend";

it("saves ordered choices and preserves legacy language codes across visits", async () => {
  resetStores();
  const settings = await backend.getSettings();
  settings.subtitles.languages = ["eng"];
  await backend.saveSettings(settings);
  const user = userEvent.setup();
  const view = renderApp("/settings/subtitles");
  const select = await screen.findByRole("combobox", { name: "Preferred subtitle languages" });
  expect(screen.queryByRole("option", { name: "English" })).toBeNull();
  await user.selectOptions(select, "sv");
  await user.click(await screen.findByLabelText("Move Swedish up"));
  await waitFor(async () => expect((await backend.getSettings()).subtitles.languages).toEqual(["sv", "eng"]));
  view.unmount();
  resetStores();
  renderApp("/settings/subtitles");
  await user.click(await screen.findByLabelText("Remove English"));
  await waitFor(async () => expect((await backend.getSettings()).subtitles.languages).toEqual(["sv"]));
  expect(screen.getByRole("option", { name: "English" })).toBeInTheDocument();
});
