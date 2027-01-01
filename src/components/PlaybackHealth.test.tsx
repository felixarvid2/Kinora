import { fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it } from "vitest";
import { setLanguage } from "@/i18n";
import { beginHealth, localMilestone } from "@/services/playbackHealth";
import { setMeasuring } from "@/services/startupTimes";
import { FailureAdvice, PlaybackHealth } from "./PlaybackHealth";

beforeEach(() => setLanguage("sv"));
afterEach(() => {
  setLanguage("en");
  setMeasuring(false);
});

it.each([
  ["timed out waiting for metadata", "Källan tog för lång tid", "prova en snabbare källa"],
  ["Encoder busy", "Videokodaren är upptagen", "Stoppa en annan omkodning"],
  ["Chromecast stopped responding", "Tv:n svarade inte", "anslut Cast igen"],
  ["rd_auth", "Leverantören nekade åtkomst", "Anslut ditt konto"],
  ["rd_expired", "Källan är inte längre tillgänglig", "Uppdatera källorna"],
])("explains %s with a relevant next step", (error, explanation, advice) => {
  render(<FailureAdvice error={error} />);
  expect(screen.getByRole("status")).toHaveTextContent(explanation);
  expect(screen.getByRole("status")).toHaveTextContent(advice);
});

it("explains an empty buffer even before opting in, then shows decoded frames only while measuring", () => {
  render(<PlaybackHealth s={{ paused: false, buffering: true, cacheSeconds: 0 }} />);
  fireEvent.click(screen.getByRole("button", { name: "Vad händer med uppspelningen?" }));
  expect(screen.getByRole("status")).toHaveTextContent("Pausa en stund så att bufferten fylls");
  fireEvent.click(screen.getByRole("switch"));
  fireEvent.click(screen.getByRole("button", { name: "Stäng" }));
  beginHealth("local");
  localMilestone("loaded");
  localMilestone("firstFrame");
  fireEvent.click(screen.getByRole("button", { name: "Vad händer med uppspelningen?" }));
  expect(screen.getByText("Första avkodade bilden")).toBeVisible();
  fireEvent.click(screen.getByRole("switch"));
  expect(screen.queryByText("Första avkodade bilden")).toBeNull();
});
