import { describe, expect, it } from "vitest";
import { describePermission, describePluginStatus } from "./Plugins";

describe("plugins page", () => {
  it("describes permissions in words", () => {
    expect(describePermission("network:api.example.org")).toBe("Send requests to api.example.org");
    expect(describePermission("network:127.0.0.1:8080")).toBe("Send requests to 127.0.0.1:8080");
    expect(describePermission("other:thing")).toBe("other:thing");
  });

  it("describes a plugin's state", () => {
    expect(describePluginStatus({ status: "running", error: null })).toBe("Running");
    expect(describePluginStatus({ status: "disabled", error: null })).toBe("Turned off");
    expect(describePluginStatus({ status: "failed", error: "bad component" })).toBe("Not running · bad component");
  });
});
