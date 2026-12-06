// SPDX-License-Identifier: FSL-1.1-MIT
// @vitest-environment happy-dom
// Step 7a W1 (increment 4): the approval review in the panel page. The payload gains
// `review: { title, body, keys }`; the page shows the title, the body in `div.so-review-body` (overflow auto: the
// wheel scrolls it) and the key hint. Everything is untrusted text: textContent only, never innerHTML, never a class
// or attribute taken from the payload. Plan: draft/step-7a-plan.md (f), (i), W1, X3. W2/W3 (Rust) are in
// safety_review_eval_tests.rs and safety_review_tests.rs.
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { beforeEach, describe, expect, it } from "vitest";
import { Window } from "happy-dom";
import { installSoPanel, renderPayload } from "../../../desktop/src/so/panel/render";

type SoPanel = { set: (p: unknown) => void };
let w: Window;
const win = () => w as unknown as { soPanel?: SoPanel };
const asWin = () => w as unknown as globalThis.Window;
let root: HTMLElement;
beforeEach(() => {
  w = new Window();
  root = w.document.createElement("div") as unknown as HTMLElement;
  root.id = "panel";
  w.document.body.appendChild(root as never);
});

const review = (body: string, title = "New Google Doc: causes of WWII", keys = "Hold Fn and press Enter to paste this into a new Doc · Fn+Esc to skip") => ({
  v: 1,
  lines: [{ text: "Waiting for your OK", kind: "info" }],
  review: { title, body, keys },
});
const bodyEl = () => root.querySelector("div.so-review-body") as HTMLElement | null;

describe("W1 the review body is text", () => {
  it("renders <img src=x onerror=...> as text inside div.so-review-body, with no nested element", () => {
    const evil = "<img src=x onerror=alert(1)>";
    expect(renderPayload(root, review(evil))).toBe(true);
    const el = bodyEl();
    expect(el, "div.so-review-body").not.toBeNull();
    expect(el!.tagName).toBe("DIV");
    expect(el!.textContent).toBe(evil);
    expect(el!.children.length).toBe(0);
    expect(root.querySelectorAll("img").length).toBe(0);
    expect(root.querySelectorAll("div.so-review-body").length).toBe(1);
  });

  it("scripts, iframes, links and entities in body, title and keys stay literal text", () => {
    const body = "<script>alert(1)</script><iframe src=//x></iframe><a href=javascript:1>x</a> &lt;b&gt; &amp;";
    const title = "<b>bold title</b>";
    const keys = "<i onclick=alert(1)>keys</i>";
    renderPayload(root, review(body, title, keys));
    expect(root.querySelectorAll("script,iframe,a,b,i,img").length).toBe(0);
    expect(bodyEl()!.textContent).toBe(body);
    const text = root.textContent ?? "";
    expect(text).toContain(title);
    expect(text).toContain(keys);
    expect(root.querySelectorAll("[onclick],[onerror]").length).toBe(0);
  });

  it("keeps line breaks and spaces of the draft exactly", () => {
    const body = "Heading\n\n  indented line\nlast line, no trailing newline";
    renderPayload(root, review(body));
    expect(bodyEl()!.textContent).toBe(body);
  });

  it("shows title, then body, then the key hint, in that order", () => {
    renderPayload(root, review("BODY-TEXT", "TITLE-TEXT", "KEYS-TEXT"));
    const t = root.textContent ?? "";
    expect(t.indexOf("TITLE-TEXT")).toBeGreaterThanOrEqual(0);
    expect(t.indexOf("TITLE-TEXT")).toBeLessThan(t.indexOf("BODY-TEXT"));
    expect(t.indexOf("BODY-TEXT")).toBeLessThan(t.indexOf("KEYS-TEXT"));
  });

  it("works through window.soPanel.set too", () => {
    installSoPanel(asWin(), root);
    win().soPanel!.set(review("via the frozen API"));
    expect(bodyEl()?.textContent).toBe("via the frozen API");
  });
});

describe("W1 no innerHTML, no class or attribute from the payload", () => {
  it("never calls an HTML-parsing setter (innerHTML, outerHTML, insertAdjacentHTML)", () => {
    const calls: string[] = [];
    const probe = w.document.createElement("div");
    const restore: Array<() => void> = [];
    for (const prop of ["innerHTML", "outerHTML"]) {
      let proto: object | null = Object.getPrototypeOf(probe);
      while (proto && !Object.prototype.hasOwnProperty.call(proto, prop)) proto = Object.getPrototypeOf(proto);
      if (!proto) continue;
      const d = Object.getOwnPropertyDescriptor(proto, prop)!;
      if (!d.set) continue;
      const target = proto;
      Object.defineProperty(target, prop, { ...d, set(v: string) { calls.push(`${prop}=${String(v).slice(0, 20)}`); d.set!.call(this, v); } });
      restore.push(() => Object.defineProperty(target, prop, d));
    }
    let proto2: object | null = Object.getPrototypeOf(probe);
    while (proto2 && !Object.prototype.hasOwnProperty.call(proto2, "insertAdjacentHTML")) proto2 = Object.getPrototypeOf(proto2);
    if (proto2) {
      const orig = (proto2 as Record<string, unknown>).insertAdjacentHTML as (...a: unknown[]) => unknown;
      (proto2 as Record<string, unknown>).insertAdjacentHTML = function (this: unknown, ...a: unknown[]) {
        calls.push("insertAdjacentHTML");
        return orig.apply(this, a);
      };
      restore.push(() => ((proto2 as Record<string, unknown>).insertAdjacentHTML = orig));
    }
    try {
      renderPayload(root, review("<img src=x onerror=alert(1)>", "<b>t</b>", "<i>k</i>"));
    } finally {
      restore.forEach((f) => f());
    }
    expect(calls).toEqual([]);
    expect(bodyEl(), "the review must have rendered for this check to mean anything").not.toBeNull();
  });

  it("the body element has only the fixed class and no attribute from the payload", () => {
    const p = review("b");
    (p.review as Record<string, unknown>).class = 'x" onclick="alert(1)';
    (p.review as Record<string, unknown>).id = "evil";
    (p.review as Record<string, unknown>).style = "display:none";
    renderPayload(root, p);
    const el = bodyEl()!;
    expect(el.getAttributeNames().sort()).toEqual(["class"]);
    expect(Array.from(el.classList)).toEqual(["so-review-body"]);
    expect(root.querySelectorAll("[onclick],[id=evil],[style]").length).toBe(0);
  });
});

describe("W1 the review comes and goes with the payload", () => {
  it("a later payload without a review removes the review body (back to the compact lines)", () => {
    renderPayload(root, review("long draft"));
    expect(bodyEl()).not.toBeNull();
    renderPayload(root, { v: 1, lines: [{ text: "Stopped", kind: "info" }] });
    expect(bodyEl()).toBeNull();
    expect(root.textContent).toBe("Stopped");
  });

  it("a newer review replaces the older one (no stacking)", () => {
    renderPayload(root, review("first draft"));
    renderPayload(root, review("second draft"));
    expect(root.querySelectorAll("div.so-review-body").length).toBe(1);
    expect(bodyEl()!.textContent).toBe("second draft");
    expect(root.textContent ?? "").not.toContain("first draft");
  });

  it("an empty body still renders the review (title and keys), without throwing", () => {
    expect(() => renderPayload(root, review(""))).not.toThrow();
    expect(root.textContent ?? "").toContain("New Google Doc");
  });
});

describe("W1 bad review shapes never throw or inject", () => {
  const bad: unknown[] = [
    null,
    5,
    "str",
    [],
    ["title", "body", "keys"],
    {},
    { title: 1, body: 2, keys: 3 },
    { title: "t" },
    { body: { toString: "x" } },
    JSON.parse('{"title":"t","body":"b","keys":"k","__proto__":{"polluted":1}}'),
  ];
  it("ignores or neutralises them; the page stays usable afterwards", () => {
    installSoPanel(asWin(), root);
    for (const r of bad) {
      expect(() => win().soPanel!.set({ v: 1, lines: [{ text: "x", kind: "info" }], review: r })).not.toThrow();
      expect(root.querySelectorAll("img,script,iframe").length).toBe(0);
    }
    expect(({} as Record<string, unknown>).polluted).toBeUndefined();
    win().soPanel!.set(review("still works"));
    expect(bodyEl()?.textContent).toBe("still works");
  });
});

describe("W1 the review is scrollable by wheel (CSS) and the page stays IPC-free", () => {
  const dir = join(dirname(fileURLToPath(import.meta.url)), "../../../desktop/src/so/panel");
  it("panel.css gives div.so-review-body overflow auto", () => {
    const css = readFileSync(join(dir, "panel.css"), "utf8");
    const rule = /\.so-review-body\s*\{([^}]*)\}/.exec(css);
    expect(rule, ".so-review-body rule").not.toBeNull();
    expect(rule![1]).toMatch(/overflow(-y)?\s*:\s*(auto|scroll)/);
  });
  it("render.ts still has no innerHTML, invoke or __TAURI__ in code (comments aside)", () => {
    const code = readFileSync(join(dir, "render.ts"), "utf8")
      .split("\n")
      .filter((l) => !l.trim().startsWith("//") && !l.trim().startsWith("*") && !l.trim().startsWith("/*"))
      .join("\n");
    for (const bad of ["innerHTML", "outerHTML", "insertAdjacentHTML", "invoke", "__TAURI__", "eval(", "new Function"]) {
      expect(code.includes(bad), bad).toBe(false);
    }
  });
});

// Review inc 4 SF2: Rust caps the draft at 16,000 characters (code points); JS string length counts UTF-16 code
// units, so an emoji counts 2. The panel must show every character Rust will paste, and never cut a surrogate pair.
describe("W1 emoji and astral characters in the review body (SF2)", () => {
  const lone = /[\uD800-\uDBFF](?![\uDC00-\uDFFF])|(?<![\uD800-\uDBFF])[\uDC00-\uDFFF]/;
  const shown = (body: string) => {
    expect(renderPayload(root, review(body))).toBe(true);
    return bodyEl()!.textContent ?? "";
  };

  it("a 16,000-character body of emoji (32,000 code units) is shown in full", () => {
    const body = "😀".repeat(16_000);
    expect(Array.from(body).length).toBe(16_000);
    expect(shown(body)).toBe(body);
  });

  it("a 16,000-character body with one emoji at the very end is shown in full (no cut inside the pair)", () => {
    const body = "a".repeat(15_999) + "😀";
    expect(Array.from(body).length).toBe(16_000);
    const out = shown(body);
    expect(out).toBe(body);
    expect(lone.test(out)).toBe(false);
  });

  it("a mixed 16,000-character body (accents, CJK, emoji, newlines) equals the payload body", () => {
    const unit = "café 漢字 😀\n<img src=x onerror=alert(1)> 🎉";
    let body = "";
    while (Array.from(body).length + Array.from(unit).length <= 16_000) body += unit;
    body += "x".repeat(16_000 - Array.from(body).length);
    expect(Array.from(body).length).toBe(16_000);
    expect(shown(body)).toBe(body);
    expect(root.querySelectorAll("img").length).toBe(0);
  });

  it("whatever is shown never contains a lone surrogate, even for a body far over the cap", () => {
    for (const body of ["😀".repeat(40_000), "a" + "😀".repeat(40_000), "a".repeat(15_999) + "😀".repeat(5_000)]) {
      expect(lone.test(shown(body))).toBe(false);
    }
  });
});
