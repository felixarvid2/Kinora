import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { renderApp, resetStores, settleRoute } from "@/test/app";
import { backend } from "@/services/backend";
import { setLanguage } from "@/i18n";
import { SubtitleLanguages } from "./SubtitleLanguages";

it("saves ordered choices and preserves legacy language codes across visits", async () => {
  resetStores();
  const settings = await backend.getSettings();
  settings.subtitles.languages = ["eng"];
  await backend.saveSettings(settings);
  const user = userEvent.setup();
  const view = renderApp("/settings/subtitles");
  await settleRoute();
  const select = await screen.findByRole("combobox", { name: "Preferred subtitle languages" });
  expect(screen.queryByRole("option", { name: "English" })).toBeNull();
  expect(screen.getAllByRole("option")[1]).toHaveTextContent("Swedish");
  await user.selectOptions(select, "sv");
  await user.click(await screen.findByLabelText("Move Swedish up"));
  await waitFor(async () => expect((await backend.getSettings()).subtitles.languages).toEqual(["sv", "eng"]));
  view.unmount();
  resetStores();
  renderApp("/settings/subtitles");
  await settleRoute();
  await user.click(await screen.findByLabelText("Remove English"));
  await waitFor(async () => expect((await backend.getSettings()).subtitles.languages).toEqual(["sv"]));
  expect(screen.getByRole("option", { name: "English" })).toBeInTheDocument();
});

it.each(["en", "sv"] as const)("shows only unique names in %s even without WebView language data", (ui) => {
  setLanguage(ui);
  const names = vi.spyOn(Intl, "DisplayNames").mockImplementation(function () {
    throw new Error("Missing language data");
  });
  try {
    render(<SubtitleLanguages values={[]} onChange={vi.fn()} />);
    const labels = screen.getAllByRole("option").slice(1).map((option) => option.textContent);
    expect(labels).toHaveLength(187);
    expect(labels.slice(0, 2)).toEqual(ui === "sv" ? ["engelska", "svenska"] : ["English", "Swedish"]);
    expect(labels.slice(2)).toEqual(labels.slice(2).sort(new Intl.Collator(ui).compare));
    expect(new Set(labels).size).toBe(labels.length);
    expect(labels.every((name) => name && !/^[a-z]{2}$/i.test(name))).toBe(true);
    expect(labels).toEqual(expect.arrayContaining(ui === "sv"
      ? ["afar", "abchaziska", "avestiska", "akan", "aragonesiska", "assamesiska", "svenska", "engelska"]
      : ["Afar", "Abkhazian", "Avestan", "Akan", "Aragonese", "Assamese", "Swedish", "English"]));
    expect(names).not.toHaveBeenCalled();
  } finally {
    names.mockRestore();
    setLanguage("en");
  }
});

it("groups saved aliases and removes them together while preserving order", async () => {
  const change = vi.fn();
  render(<SubtitleLanguages values={["SWE", "sv", "eng", "en", "fre", "fra", "fr", "pt_BR"]} onChange={change} />);
  expect(screen.getAllByLabelText(/^Remove /).map((button) => button.getAttribute("aria-label"))).toEqual([
    "Remove Swedish", "Remove English", "Remove French", "Remove Brazilian Portuguese",
  ]);
  expect(screen.queryByRole("option", { name: /^(Swedish|English|French|Brazilian Portuguese)$/ })).toBeNull();
  await userEvent.click(screen.getByLabelText("Remove Swedish"));
  expect(change).toHaveBeenCalledWith(["eng", "fre", "pt_BR"]);
});
