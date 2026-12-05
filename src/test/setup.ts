import "@testing-library/jest-dom/vitest";
import { afterEach } from "vitest";
import { cleanup } from "@testing-library/react";
import { resetMock } from "@/services/mock";

afterEach(() => {
  cleanup();
  resetMock();
});
