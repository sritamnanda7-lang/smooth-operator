// SPDX-License-Identifier: FSL-1.1-MIT
// What the first Mac run (2026-12-06) taught the checks: static promises, since the checks need a live browser.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

const CHECKS = join(import.meta.dirname, "..", "..", "..", "scripts", "rig", "checks");
const src = (f: string) => readFileSync(join(CHECKS, f), "utf8");

describe("yt_playing waits out ads", () => {
  const c = src("yt_playing.mjs");
  it("polls up to 30 s while an ad shows, then reports ad_timeout as inconclusive (not a fail)", () => {
    expect(c).toContain("export const AD_WAIT_MS = 30000;");
    expect(c).toMatch(/a\.ad && Date\.now\(\) - t0 < adWait/);
    expect(c).toContain('{ pass: false, inconclusive: true, code: "ad_timeout" }');
    expect(c).not.toContain('code: "ad_showing"');
  });
});

describe("cleanup.mjs selectors verified on the Mac", () => {
  const c = src("cleanup.mjs");
  it("fronts the tab and dismisses only a one-button notice before clicking", () => {
    expect(c).toContain("await page.bringToFront();");
    expect(c).toMatch(/\(await btn\.count\(\)\) === 1/);
    expect(c.indexOf("dismissNotice(page)")).toBeGreaterThan(-1);
  });
  it("closes the Calendar editor with its own cancel button and waits to leave /eventedit", () => {
    expect(c).toContain('page.locator("#xCancelBu").click(');
    expect(c).toMatch(/waitForURL\(\(u\) => !\/eventedit\/\.test\(u\.pathname\)/);
  });
  it("opens the Docs File menu by hover + mousedown and proves the trash by the disabled item", () => {
    expect(c).toContain('page.locator("#docs-file-menu").hover(');
    expect(c).toContain("await page.mouse.down();");
    expect(c).toContain('getAttribute("aria-disabled"');
    expect(c).toContain('code: "not_trashed"');
  });
});

describe("F8: after a mid-task quit, nothing further happens in the test browser", async () => {
  const { sameTabs } = await import(join(CHECKS, "no_navigation.mjs"));
  const c = src("no_navigation.mjs");
  it("passes only when the tab count and every URL are unchanged", () => {
    expect(sameTabs(["a", "b"], ["a", "b"])).toBe(true);
    expect(sameTabs(["a"], ["a", "b"])).toBe(false); // new tab
    expect(sameTabs(["a", "b"], ["a"])).toBe(false); // closed tab
    expect(sameTabs(["a", "b"], ["a", "c"])).toBe(false); // navigation
  });
  it("watches for 5 s by default, never requires a /watch tab, and prints no URLs", () => {
    expect(c).toContain(": 5000;");
    expect(c).not.toContain("pagesOn"); // counts every tab, not YouTube /watch tabs
    expect(c).toMatch(/code: `tabs=\$\{before\.length\}->\$\{after\.length\} changed=/);
  });
});
