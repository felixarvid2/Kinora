import { readFileSync } from "node:fs";
import { join } from "node:path";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { setLanguage, t } from "@/i18n";
import { explain } from "@/lib/errors";
import { backend } from "@/services/backend";
import { ListDialog } from "./Lists";

afterEach(() => setLanguage("en"));

function renderDialog() {
  const saved = vi.fn();
  render(
    <ListDialog
      open
      noun="collection"
      onClose={() => undefined}
      onSave={async ({ name, description, rules }) => saved(await backend.createCollection(name, description, rules))}
    />,
  );
  return saved;
}

describe("the rules editor", () => {
  it.each([
    ["en", "The first year is after the last year.", "The limit must be between 1 and 1000."],
    ["sv", "Det första året är efter det sista.", "Maxantalet måste vara mellan 1 och 1000."],
  ] as const)("shows why rules are refused, and saves them once put right (%s)", async (language, years, limit) => {
    setLanguage(language);
    const saved = renderDialog();
    const user = userEvent.setup();
    await user.type(screen.getByRole("textbox", { name: t("Name") }), "Nineties");
    await user.click(screen.getByText(t("Smart")));
    const from = screen.getByRole("textbox", { name: t("From year") });
    await user.type(from, "1999");
    await user.type(screen.getByRole("textbox", { name: t("To year") }), "1990");
    await user.click(screen.getByRole("button", { name: t("Create") }));
    expect(await screen.findByRole("alert")).toHaveTextContent(years);

    await user.clear(from);
    await user.type(screen.getByRole("textbox", { name: t("Limit") }), "5000");
    await user.click(screen.getByRole("button", { name: t("Create") }));
    await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent(limit));
    expect(saved).not.toHaveBeenCalled();

    await user.clear(screen.getByRole("textbox", { name: t("Limit") }));
    await user.click(screen.getByRole("button", { name: t("Create") }));
    await waitFor(() => expect(saved).toHaveBeenCalled());
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("has a Swedish sentence for every check in the backend", () => {
    const source = readFileSync(join(__dirname, "../../crates/kinora-db/src/lists.rs"), "utf8");
    const start = source.indexOf("pub fn parse_rules(");
    const checks = source.slice(start, source.indexOf("\nconst ITEM_KINDS", start));
    const messages = [...checks.matchAll(/(?:DbError::Invalid|bad)\(\s*(?:format!\(\s*)?"([^"]+)"/g)].map((m) => m[1]!.replace(/\{\w*\}/g, "7"));
    expect(messages.length).toBeGreaterThanOrEqual(7);
    setLanguage("sv");
    for (const m of messages) expect(explain(`invalid data: ${m}`).toLowerCase(), m).not.toBe(m.toLowerCase());
    expect(explain("the disk is full")).toBe("the disk is full");
  });
});
