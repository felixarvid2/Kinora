import "@testing-library/jest-dom/vitest";
import { afterEach, beforeAll } from "vitest";
import { prepareLanguage } from "@/i18n";
import { cleanup } from "@testing-library/react";
import { resetMock } from "@/services/mock";

// Component tests can switch the language directly, outside Settings.
beforeAll(() => prepareLanguage("sv"));

afterEach(() => {
  cleanup();
  resetMock();
});

// jsdom draws <dialog> but cannot open it.
HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) {
  this.setAttribute("open", "");
};
HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
  this.removeAttribute("open");
};
