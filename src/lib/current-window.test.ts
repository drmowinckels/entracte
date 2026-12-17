import { afterEach, describe, expect, it, vi } from "vitest";
import { currentWindowLabel } from "./current-window";

describe("currentWindowLabel", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("returns null outside Tauri", () => {
    expect(currentWindowLabel()).toBeNull();
  });

  it("returns the Tauri window label when the internals are present", () => {
    vi.stubGlobal("__TAURI_INTERNALS__", {
      metadata: {
        currentWindow: { label: "overlay-1" },
        currentWebview: { label: "overlay-1" },
      },
      invoke: vi.fn(),
      transformCallback: vi.fn(),
    });
    expect(currentWindowLabel()).toBe("overlay-1");
  });
});
