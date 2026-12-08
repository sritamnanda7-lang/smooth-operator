// SPDX-License-Identifier: FSL-1.1-MIT
// Rig R4: the read-only lint (scripts/rig/lib/lint.mjs). A check may look at a page, never touch it; only
// checks/cleanup.mjs may mutate, and no other check may import it.
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { lintSource } from "../../../scripts/rig/lib/lint.mjs";

const CHECKS = join(import.meta.dirname, "..", "..", "..", "scripts", "rig", "checks");
const rules = (src: string, file = "x.mjs") => lintSource(src, { file }).map((v: { rule: string }) => v.rule);
const flagged = (src: string) => expect(rules(src).length, src).toBeGreaterThan(0);
const clean = (src: string) => expect(lintSource(src, { file: "x.mjs" }), src).toEqual([]);

describe("calls that act on the page or browser are rejected", () => {
  const calls = ["click", "dblclick", "fill", "type", "press", "check", "uncheck", "selectOption", "setInputFiles", "dispatchEvent", "hover", "tap", "focus", "goto", "reload", "goBack", "close", "setContent", "route", "addInitScript", "addScriptTag", "exposeFunction", "newPage", "newContext", "newCDPSession", "bringToFront", "addCookies"];
  for (const c of calls) {
    it(`.${c}() is flagged`, () => flagged(`await page.${c}("x");`));
  }
  it("is flagged through a locator chain, optional chaining and across lines", () => {
    flagged(`await page.locator("a").first().click();`);
    flagged(`await page?.click("a");`);
    flagged(`await page\n  .locator("a")\n  .fill("x");`);
  });
  it("is flagged through bracket access and computed calls", () => {
    flagged(`await page["click"]("a");`);
    flagged("await page[`goto`]('https://x');");
    flagged(`const m = "click"; await page[m]("a");`);
  });
  it("input devices are flagged even without a call", () => {
    flagged(`const k = page.keyboard;`);
    flagged(`await page.mouse.move(1, 2);`);
    flagged(`page.touchscreen`);
  });
  it("reports the line number", () => {
    const v = lintSource(`const a = 1;\nconst b = 2;\nawait page.click("x");\n`, { file: "x.mjs" });
    expect(v[0].line).toBe(3);
  });
  it("ignores calls that only appear in comments", () => {
    clean(`// page.click("x") would be bad\n/* page.fill("y") */\nconst a = 1;`);
  });
});

describe("forbidden names are flagged without a call too (review fix round 1)", () => {
  it("property access that is not a call", () => {
    expect(rules(`const f = page.click;`)).toContain("forbidden-access");
    expect(rules(`const f = page?.goto;`)).toContain("forbidden-access");
    expect(rules(`const f = page\n  .fill;`)).toContain("forbidden-access");
    expect(rules(`handlers.push(page.locator("a").click);`)).toContain("forbidden-access");
  });
  it("bind, call and apply", () => {
    flagged(`await page.click.call(page, "x");`);
    flagged(`const f = page.fill.bind(page);`);
    flagged(`f.apply(page, ["x"]);`);
    flagged(`Function.prototype.call.call(g, page);`);
  });
  it("Reflect", () => {
    expect(rules(`Reflect.apply(page.click, page, ["x"]);`)).toContain("reflect");
    expect(rules(`const g = Reflect.get(page, "click");`)).toContain("reflect");
  });
  it("destructuring a forbidden name, in a declaration, an assignment and a parameter", () => {
    expect(rules(`const { click } = page;`)).toContain("destructure");
    expect(rules(`const { click: c, fill } = page.locator("a");`)).toContain("destructure");
    expect(rules(`let g; ({ goto: g } = page);`)).toContain("destructure");
    expect(rules(`const h = ({ keyboard }) => keyboard;`)).toContain("destructure");
  });
  it("harmless destructuring, object literals and reads stay clean", () => {
    clean(`const { url, title } = info;\nconst o = { a: 1, b: 2 };\nconst n = list.length;`);
    clean(`const t = await page.title();\nconst u = page.url();\nconst c = await page.locator("a").count();`);
  });
});

describe("evaluate", () => {
  it("allows a read-only page function", () => {
    clean(`const r = await page.evaluate(() => { const v = document.querySelector("video"); return v ? v.paused : null; });`);
    clean(`await page.evaluate(() => location.pathname);`);
    clean(`await page.$eval("video", (v) => v.currentTime);`);
  });
  it("allows a named function defined in the same file and lints its body", () => {
    clean(`const read = () => { const v = document.querySelector("video"); return v.paused; };\nawait page.evaluate(read);`);
    expect(rules(`const read = () => { document.title = "x"; };\nawait page.evaluate(read);`)).toContain("evaluate-side-effect");
  });
  it("rejects a named function that cannot be found", () => {
    expect(rules(`await page.evaluate(somethingImported);`)).toContain("evaluate");
  });
  it("rejects a string argument (code the lint cannot read)", () => {
    expect(rules(`await page.evaluate("document.title = 1");`)).toContain("evaluate");
  });
  const bodies = [
    `document.title = "x"`,
    `document.body.innerHTML = ""`,
    `el.value = "a"`,
    `el.count += 1`,
    `arr[0] = 1`,
    `el.n++`,
    `delete el.x`,
    `document.querySelector("a").click()`,
    `document.querySelector("form").submit()`,
    `document.querySelector("video").play()`,
    `document.querySelector("video").pause()`,
    `el.focus()`,
    `el.remove()`,
    `el.dispatchEvent(new Event("x"))`,
    `window.open("https://x")`,
    `fetch("https://x")`,
    `new XMLHttpRequest()`,
    `localStorage.setItem("a", "b")`,
    `location = "https://x"`,
    `location.assign("https://x")`,
    `document.cookie`,
    `eval("1")`,
  ];
  for (const b of bodies) {
    it(`flags a side effect in the page function: ${b}`, () => {
      expect(rules(`await page.evaluate(() => { ${b}; });`)).toContain("evaluate-side-effect");
    });
  }
  it("does not mistake comparisons and arrows for assignments", () => {
    clean(`await page.evaluate(() => { const a = document.querySelectorAll("a"); return a.length >= 1 && a[0].href != "" && a[0].id === "x" && a.length <= 5; });`);
  });
  it("covers waitForFunction and $$eval too", () => {
    expect(rules(`await page.waitForFunction(() => { document.title = "x"; });`)).toContain("evaluate-side-effect");
    expect(rules(`await page.$$eval("a", (as) => as.map((a) => { a.href = "x"; }));`)).toContain("evaluate-side-effect");
  });
});

describe("other rules", () => {
  it("rejects spawning processes, raw network and dynamic code", () => {
    flagged(`import { execSync } from "node:child_process";`);
    flagged(`import net from "node:net";`);
    flagged(`const x = eval("1");`);
    flagged(`const f = new Function("return 1");`);
  });
  it("rejects a check that imports cleanup.mjs", () => {
    expect(rules(`import { runOp } from "./cleanup.mjs";`)).toContain("imports-cleanup");
    expect(rules(`const m = await import("./cleanup");`)).toContain("imports-cleanup");
  });
  it("exempts exactly cleanup.mjs", () => {
    expect(lintSource(`await page.click("x");`, { file: "checks/cleanup.mjs" })).toEqual([]);
    expect(lintSource(`await page.click("x");`, { file: "checks/not-cleanup.mjs" }).length).toBeGreaterThan(0);
    expect(lintSource(`await page.click("x");`, { file: "checks/cleanup.mjs.bak" }).length).toBeGreaterThan(0);
  });
});

describe("the real checks", () => {
  const files = readdirSync(CHECKS).filter((f) => f.endsWith(".mjs"));
  it("there are checks to lint and cleanup.mjs is among them", () => {
    expect(files.length).toBeGreaterThanOrEqual(8);
    expect(files).toContain("cleanup.mjs");
  });
  for (const f of files.filter((x) => x !== "cleanup.mjs")) {
    it(`${f} is read-only`, () => {
      expect(lintSource(readFileSync(join(CHECKS, f), "utf8"), { file: f })).toEqual([]);
    });
  }
  it("cleanup.mjs confirms the test account before every operation and names its allowlist", () => {
    const src = readFileSync(join(CHECKS, "cleanup.mjs"), "utf8");
    expect(src).toMatch(/export const OPS = \["discard_event", "trash_doc", "verify_day_empty", "delete_saved_event"\]/);
    const run = src.split("export async function runOp")[1];
    expect(run.indexOf("confirmTestAccount(")).toBeGreaterThan(-1);
    expect(run.indexOf("confirmTestAccount(")).toBeLessThan(run.indexOf("discardEvent(context)"));
    expect(src).toContain("SO_RIG_TEST_ACCOUNT");
  });
});
