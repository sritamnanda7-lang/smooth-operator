// SPDX-License-Identifier: FSL-1.1-MIT
// What the first Mac run (2026-12-06) taught the checks: static promises, since the checks need a live browser.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { isDismissName } from "../../../scripts/rig/lib/notice.mjs";
import { sameTabs, youtubeTabCount } from "../../../scripts/rig/lib/tabs.mjs";

const CHECKS = join(import.meta.dirname, "..", "..", "..", "scripts", "rig", "checks");
const ROOT_RIG = join(import.meta.dirname, "..", "..", "..", "scripts", "rig");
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
    expect(c).toMatch(/\(await btn\.count\(\)\) !== 1\) return;/); // single button only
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

// Imports above are Playwright-free on purpose: CI does not install the rig packages (scripts/rig/package.json).
describe("F8: after a mid-task quit, nothing further happens in the test browser", () => {
  const c = src("no_navigation.mjs");
  it("passes only when the tab count and every URL are unchanged", () => {
    expect(sameTabs(["a", "b"], ["a", "b"])).toBe(true);
    expect(sameTabs(["a"], ["a", "b"])).toBe(false); // new tab
    expect(sameTabs(["a", "b"], ["a"])).toBe(false); // closed tab
    expect(sameTabs(["a", "b"], ["a", "c"])).toBe(false); // navigation
  });
  it("counts YouTube tabs by exact host, so an extra tab opened before the quit is caught", () => {
    expect(youtubeTabCount(["https://www.youtube.com/watch?v=a", "https://www.youtube.com/results?search_query=x"])).toBe(2);
    expect(youtubeTabCount(["https://www.youtube.com/watch?v=a", "https://example.com/www.youtube.com", "https://notyoutube.com/", "not a url"])).toBe(1);
    expect(youtubeTabCount([])).toBe(0);
  });
  it("fails on more than one YouTube tab even when nothing changed during the quiet period", () => {
    expect(c).toContain("pass: !changed && yt <= 1");
    expect(c).toContain('from "../lib/tabs.mjs"');
  });
  it("watches for 5 s by default, never requires a /watch tab, and prints no URLs", () => {
    expect(c).toContain(": 5000;");
    expect(c).not.toContain("pagesOn"); // counts every tab, not YouTube /watch tabs
    expect(c).toMatch(/code: `tabs=\$\{before\.length\}->\$\{after\.length\} changed=/);
  });
});

describe("no test under tests/so/rig can need playwright-core (CI does not install it)", () => {
  it("imports only Playwright-free scripts/rig/lib modules, never checks/", async () => {
    const { readdirSync } = await import("node:fs");
    for (const f of readdirSync(import.meta.dirname).filter((n) => n.endsWith(".test.ts"))) {
      const t = readFileSync(join(import.meta.dirname, f), "utf8");
      expect(t, f).not.toMatch(/(import|from)[^\n]*scripts\/rig\/checks/);
      expect(t, f).not.toMatch(/import\(\s*join\(CHECKS/);
    }
    for (const m of ["tabs", "notice", "account", "contrast", "lint", "report", "suite", "macstate"]) {
      expect(readFileSync(join(ROOT_RIG, "lib", `${m}.mjs`), "utf8"), m).not.toMatch(/playwright|_cdp/);
    }
  });
});

describe("dismissNotice clicks only a harmless single button", () => {
  it("accepts Got it / OK / Dismiss / No thanks and nothing else", () => {
    for (const n of ["Got it", " ok ", "DISMISS", "No thanks"]) expect(isDismissName(n), n).toBe(true);
    for (const n of ["Delete", "Send", "Got it, delete", "Accept all", "", null, undefined]) expect(isDismissName(n as string), String(n)).toBe(false);
  });
  it("cleanup.mjs gates the click on the name", () => {
    const c = src("cleanup.mjs");
    expect(c).toMatch(/\(await btn\.count\(\)\) !== 1\) return;/);
    expect(c).toContain("if (isDismissName(name)) await btn.click(");
  });
});

describe("small hardening nits", () => {
  it("yt_playing clamps adWaitMs to 0..60000", () => {
    expect(src("yt_playing.mjs")).toContain("Math.min(60000, Math.max(0, params.adWaitMs))");
  });
  it("run.sh stop removes ext-dir along with the marker", () => {
    const stop = readFileSync(join(ROOT_RIG, "run.sh"), "utf8").split("\nstop() {")[1].split("\n}\n")[0];
    expect(stop).toContain('rm -f "$RIG/ext-dir"');
  });
});
