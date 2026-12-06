// SPDX-License-Identifier: FSL-1.1-MIT
// Rig R4 / step-6 F9: popup readability = WCAG contrast of the code field.
import { describe, expect, it } from "vitest";
import { contrastRatio, isReadable, parseCssColor } from "../../../scripts/rig/lib/contrast.mjs";

describe("parseCssColor", () => {
  it("parses rgb and rgba", () => {
    expect(parseCssColor("rgb(0, 0, 0)")).toEqual([0, 0, 0, 1]);
    expect(parseCssColor("rgba(255, 255, 255, 0.5)")).toEqual([255, 255, 255, 0.5]);
  });
  it("rejects anything else", () => {
    for (const s of ["red", "#fff", "rgb(300, 0, 0)", "", "rgb(1,2)"]) expect(parseCssColor(s), s).toBeNull();
  });
});

describe("contrastRatio", () => {
  it("black on white is 21", () => expect(contrastRatio("rgb(0, 0, 0)", "rgb(255, 255, 255)")).toBeCloseTo(21, 5));
  it("same colour is 1", () => expect(contrastRatio("rgb(10, 20, 30)", "rgb(10, 20, 30)")).toBeCloseTo(1, 5));
  it("is symmetric in which colour is lighter", () => {
    expect(contrastRatio("rgb(255, 255, 255)", "rgb(0, 0, 0)")).toBeCloseTo(21, 5);
  });
  it("matches the known value for #767676 on white (4.54)", () => {
    expect(contrastRatio("rgb(118, 118, 118)", "rgb(255, 255, 255)")).toBeCloseTo(4.54, 2);
  });
  it("composites a translucent foreground over the background", () => {
    const half = contrastRatio("rgba(0, 0, 0, 0.5)", "rgb(255, 255, 255)")!;
    expect(half).toBeGreaterThan(3);
    expect(half).toBeLessThan(21);
  });
  it("is null for an unparsable colour or a translucent background", () => {
    expect(contrastRatio("blue", "rgb(0, 0, 0)")).toBeNull();
    expect(contrastRatio("rgb(0, 0, 0)", "rgba(255, 255, 255, 0.5)")).toBeNull();
  });
});

describe("isReadable", () => {
  it("passes dark text on light and light text on dark", () => {
    expect(isReadable("rgb(30, 30, 30)", "rgb(255, 255, 255)")).toBe(true);
    expect(isReadable("rgb(235, 235, 235)", "rgb(30, 30, 30)")).toBe(true);
  });
  it("fails dark text on a dark field (the step-6 popup bug) and grey on white", () => {
    expect(isReadable("rgb(30, 30, 30)", "rgb(40, 40, 40)")).toBe(false);
    expect(isReadable("rgb(150, 150, 150)", "rgb(255, 255, 255)")).toBe(false);
  });
  it("is false when a colour cannot be parsed", () => expect(isReadable("x", "rgb(0, 0, 0)")).toBe(false));
});
