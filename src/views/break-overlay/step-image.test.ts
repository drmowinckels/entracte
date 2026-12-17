import { describe, expect, it } from "vitest";
import { showsStepImage } from "./step-image";

describe("showsStepImage", () => {
  it("shows on the named window only", () => {
    expect(showsStepImage("overlay-1", "overlay-1")).toBe(true);
    expect(showsStepImage("overlay-1", "overlay-0")).toBe(false);
  });

  it("shows everywhere when the backend named no window or the label is unknown", () => {
    expect(showsStepImage(undefined, "overlay-0")).toBe(true);
    expect(showsStepImage("overlay-1", null)).toBe(true);
  });
});
