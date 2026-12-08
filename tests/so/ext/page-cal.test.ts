// @vitest-environment happy-dom
// SPDX-License-Identifier: FSL-1.1-MIT
// 7a increment 5 (plan E2/E3/E5, spike Y1/Y2): chrome-extension/lib/page.js `calClick(sel, which)` and `docsReady(sel)`.
// Both are injected with chrome.scripting.executeScript, so each is rebuilt from its source text (no closure, no import).
// DOM shapes are the ones the 2026-12-08 spike found: Save = button#xSaveBu (aria-label "Save"); the invitation dialog is a
// visible [role=dialog] whose text matches /send invitation emails/i with buttons "Back to editing", "Don't send", "Send";
// a separate [role=alertdialog] ("Manage Meet call settings" / "Got it") may be on screen and is never touched.
// Docs is ready when `#docs-editor .kix-appview-editor` exists, the active element is `iframe.docs-texteventtarget-iframe`
// and `.kix-cursor` exists. Both functions take page.js's exported SEL as their first argument.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import * as page from "../../../chrome-extension/lib/page.js";

const SEL = (page as any).SEL;
const rebuilt = (name: string) => {
  const f = (page as any)[name];
  expect(typeof f, `page.js must export ${name}`).toBe("function");
  return new Function(`return (${f.toString()})`)() as (...a: any[]) => any;
};

const EDIT = "https://calendar.google.com/calendar/u/0/r/eventedit?action=TEMPLATE&text=Review";
const SAVE = `<button id="xSaveBu" aria-label="Save" jsname="x8hlje"><span>Save</span></button>`;
const INVITE = (extra = "", style = "") =>
  `<div role="dialog" ${style} aria-modal="true"><h2>Would you like to send invitation emails to Google Calendar guests?</h2><div>${extra}<button data-mdc-dialog-action="cancel">Back to editing</button><button jsname="di8rgd">Don't send</button><button jsname="deA65">Send</button></div></div>`;
const TIP = `<div role="alertdialog"><h2>Manage Meet call settings</h2><button>Got it</button></div>`;
const setCal = (html: string) => {
  (window as any).happyDOM.setURL(EDIT);
  document.body.innerHTML = html;
};
/** Records which buttons were clicked (by text), through the real prototype so any call path is seen. */
function watchClicks() {
  const clicked: string[] = [];
  vi.spyOn(HTMLElement.prototype, "click").mockImplementation(function (this: HTMLElement) {
    clicked.push((this.textContent ?? "").trim() || this.id);
  });
  return clicked;
}
const calClick = () => rebuilt("calClick");
const docsReady = () => rebuilt("docsReady");

beforeEach(() => {
  setCal("");
});
afterEach(() => {
  vi.restoreAllMocks();
});

describe("E2 calClick: the Save button", () => {
  it("SEL names the Save and Send selectors; the function survives being rebuilt from its source", () => {
    expect(SEL && typeof SEL === "object").toBe(true);
    expect(SEL.calSave, "SEL.calSave").toContain("#xSaveBu");
    expect(typeof SEL.calSend).toBe("string");
    expect(typeof calClick()).toBe("function");
  });
  it("an enabled Save: clicked once, answer {s:'clicked'} and nothing else in the object", () => {
    setCal(SAVE);
    const clicked = watchClicks();
    const r = calClick()(SEL, "save");
    expect(r).toEqual({ s: "clicked" });
    expect(clicked).toEqual(["Save"]);
  });
  it("Save missing: none, no click", () => {
    setCal(`<button>Cancel</button><div>nothing here</div>`);
    const clicked = watchClicks();
    expect(calClick()(SEL, "save")).toEqual({ s: "none" });
    expect(clicked).toEqual([]);
  });
  it("Save disabled (disabled attribute or aria-disabled): disabled, no click", () => {
    for (const attrs of ["disabled", `aria-disabled="true"`, `disabled aria-disabled="true"`]) {
      setCal(`<button id="xSaveBu" aria-label="Save" ${attrs}>Save</button>`);
      const clicked = watchClicks();
      expect(calClick()(SEL, "save"), attrs).toEqual({ s: "disabled" });
      expect(clicked, attrs).toEqual([]);
      vi.restoreAllMocks();
    }
  });
  it("the fallback button[aria-label=Save] works when #xSaveBu is gone; another button that merely says Save is never clicked", () => {
    setCal(`<button aria-label="Save as draft">Save as draft</button><button aria-label="Save"><span>Save</span></button>`);
    let clicked = watchClicks();
    expect(calClick()(SEL, "save")).toEqual({ s: "clicked" });
    expect(clicked).toEqual(["Save"]);
    vi.restoreAllMocks();
    setCal(`<button aria-label="Save as draft">Save as draft</button><div>Save</div><a href="#">Save</a>`);
    clicked = watchClicks();
    expect(calClick()(SEL, "save")).toEqual({ s: "none" });
    expect(clicked).toEqual([]);
  });
  it("never clicks Send when asked for save (and the other way round)", () => {
    setCal(SAVE + INVITE());
    let clicked = watchClicks();
    calClick()(SEL, "save");
    expect(clicked).toEqual(["Save"]);
    vi.restoreAllMocks();
    clicked = watchClicks();
    calClick()(SEL, "send");
    expect(clicked).toEqual(["Send"]);
  });
  it("an unknown or hostile `which`: none, no click", () => {
    setCal(SAVE + INVITE());
    const clicked = watchClicks();
    for (const w of ["", "SAVE", "Save", "delete", "dont_send", "__proto__", undefined, null, 5, { toString: () => "save" }]) {
      expect(calClick()(SEL, w as never), String(w)).toEqual({ s: "none" });
    }
    expect(clicked).toEqual([]);
  });
});

describe("E2 calClick: the invitation dialog", () => {
  it("clicks exactly the button 'Send': not 'Don't send', not 'Back to editing'; once", () => {
    setCal(SAVE + INVITE());
    const clicked = watchClicks();
    expect(calClick()(SEL, "send")).toEqual({ s: "clicked" });
    expect(clicked).toEqual(["Send"]);
  });
  it("no dialog yet: none", () => {
    setCal(SAVE);
    const clicked = watchClicks();
    expect(calClick()(SEL, "send")).toEqual({ s: "none" });
    expect(clicked).toEqual([]);
  });
  it("only the Meet tip (role=alertdialog, 'Got it') is on screen: none, nothing clicked", () => {
    setCal(SAVE + TIP);
    const clicked = watchClicks();
    expect(calClick()(SEL, "send")).toEqual({ s: "none" });
    expect(clicked).toEqual([]);
  });
  it("the tip and the invitation dialog together: Send is clicked, 'Got it' never", () => {
    setCal(SAVE + TIP + INVITE());
    const clicked = watchClicks();
    expect(calClick()(SEL, "send")).toEqual({ s: "clicked" });
    expect(clicked).toEqual(["Send"]);
    expect(clicked).not.toContain("Got it");
  });
  it("a dialog whose text is something else (a Send button inside it) is not the invitation dialog", () => {
    setCal(SAVE + `<div role="dialog"><h2>Delete this event?</h2><button>Cancel</button><button>Send</button></div>`);
    const clicked = watchClicks();
    expect(calClick()(SEL, "send")).toEqual({ s: "none" });
    expect(clicked).toEqual([]);
  });
  it("a 'Send' button outside any dialog is never clicked", () => {
    setCal(SAVE + `<div><button>Send</button></div>` + INVITE().replace("<button jsname=\"deA65\">Send</button>", ""));
    const clicked = watchClicks();
    expect(calClick()(SEL, "send")).toEqual({ s: "none" });
    expect(clicked).toEqual([]);
  });
  it("a hidden invitation dialog (display:none) is not used; the visible one is", () => {
    setCal(SAVE + INVITE("", `style="display:none"`));
    let clicked = watchClicks();
    expect(calClick()(SEL, "send")).toEqual({ s: "none" });
    expect(clicked).toEqual([]);
    vi.restoreAllMocks();
    setCal(SAVE + INVITE("", `style="display:none"`).replaceAll("Send", "Sxnd") + INVITE());
    clicked = watchClicks();
    expect(calClick()(SEL, "send")).toEqual({ s: "clicked" });
    expect(clicked).toEqual(["Send"]);
  });
  it("the invitation text may be any case", () => {
    setCal(SAVE + INVITE().replace("send invitation emails", "SEND INVITATION EMAILS"));
    const clicked = watchClicks();
    expect(calClick()(SEL, "send")).toEqual({ s: "clicked" });
    expect(clicked).toEqual(["Send"]);
  });
});

// ---------------------------------------------------------------- inc 5 fix round
const setCalAt = (url: string, html: string) => {
  (window as any).happyDOM.setURL(url);
  document.body.innerHTML = html;
};

describe("inc 5 nit 3: calClick answers none unless the page is calendar.google.com ... /r/eventedit", () => {
  const WRONG = [
    "https://example.com/calendar/u/0/r/eventedit?text=x",
    "https://calendar.google.com.evil.example/calendar/u/0/r/eventedit",
    "https://evilcalendar.google.com/calendar/u/0/r/eventedit",
    "https://docs.google.com/calendar/u/0/r/eventedit",
    "https://calendar.google.com/calendar/u/0/r",
    "https://calendar.google.com/calendar/u/0/r/week",
    "https://calendar.google.com/calendar/render?action=TEMPLATE&text=x",
    "https://calendar.google.com/",
    "https://example.com/?next=https://calendar.google.com/calendar/u/0/r/eventedit",
  ];
  it("save and send: none and no click on every wrong host or path", () => {
    for (const url of WRONG) for (const w of ["save", "send"]) {
      setCalAt(url, SAVE + INVITE());
      const clicked = watchClicks();
      expect(calClick()(SEL, w), `${w} on ${url}`).toEqual({ s: "none" });
      expect(clicked, `${w} on ${url}`).toEqual([]);
      vi.restoreAllMocks();
    }
  });
  it("the editor on calendar.google.com (any /u/N, with an event id or query) still works", () => {
    for (const url of ["https://calendar.google.com/calendar/u/0/r/eventedit", "https://calendar.google.com/calendar/u/2/r/eventedit/abc123?x=1", "https://calendar.google.com/calendar/r/eventedit?text=Review"]) {
      setCalAt(url, SAVE + INVITE());
      let clicked = watchClicks();
      expect(calClick()(SEL, "save"), url).toEqual({ s: "clicked" });
      expect(clicked).toEqual(["Save"]);
      vi.restoreAllMocks();
      clicked = watchClicks();
      expect(calClick()(SEL, "send"), url).toEqual({ s: "clicked" });
      expect(clicked).toEqual(["Send"]);
      vi.restoreAllMocks();
    }
  });
});

describe("inc 5 nit 4: hidden by visibility:hidden or an aria-hidden ancestor is not visible", () => {
  it("Save with visibility:hidden, or inside aria-hidden=true: none, no click; aria-hidden=false is fine", () => {
    for (const html of [
      `<button id="xSaveBu" aria-label="Save" style="visibility:hidden">Save</button>`,
      `<div aria-hidden="true"><button id="xSaveBu" aria-label="Save">Save</button></div>`,
      `<div aria-hidden="true"><div><button id="xSaveBu" aria-label="Save">Save</button></div></div>`,
      `<button id="xSaveBu" aria-label="Save" aria-hidden="true">Save</button>`,
    ]) {
      setCal(html);
      const clicked = watchClicks();
      expect(calClick()(SEL, "save"), html).toEqual({ s: "none" });
      expect(clicked, html).toEqual([]);
      vi.restoreAllMocks();
    }
    setCal(`<div aria-hidden="false"><button id="xSaveBu" aria-label="Save">Save</button></div>`);
    const clicked = watchClicks();
    expect(calClick()(SEL, "save")).toEqual({ s: "clicked" });
    expect(clicked).toEqual(["Save"]);
  });
  it("a hidden Save does not hide a visible one: the visible duplicate is clicked", () => {
    setCal(`<button aria-label="Save" style="visibility:hidden">Save</button><div aria-hidden="true"><button aria-label="Save">Save</button></div><button aria-label="Save" id="visible">Save</button>`);
    const clicked = watchClicks();
    expect(calClick()(SEL, "save")).toEqual({ s: "clicked" });
    expect(clicked).toEqual(["Save"]);
  });
  it("the invitation dialog (or its Send button) hidden that way: none, no click", () => {
    const hiddenSend = INVITE().replace(`<button jsname="deA65">`, `<button jsname="deA65" style="visibility:hidden">`);
    const ariaSend = INVITE().replace(`<button jsname="deA65">`, `<button jsname="deA65" aria-hidden="true">`);
    for (const html of [
      SAVE + INVITE("", `style="visibility:hidden"`),
      SAVE + INVITE("", `aria-hidden="true"`),
      SAVE + `<div aria-hidden="true">${INVITE()}</div>`,
      SAVE + hiddenSend,
      SAVE + ariaSend,
    ]) {
      setCal(html);
      const clicked = watchClicks();
      expect(calClick()(SEL, "send"), html).toEqual({ s: "none" });
      expect(clicked, html).toEqual([]);
      vi.restoreAllMocks();
    }
  });
  it("a hidden dialog next to a visible one: the visible one's Send is clicked", () => {
    setCal(SAVE + INVITE("", `aria-hidden="true"`) + INVITE());
    const clicked = watchClicks();
    expect(calClick()(SEL, "send")).toEqual({ s: "clicked" });
    expect(clicked).toEqual(["Send"]);
  });
});

describe("E2/E5 calClick is safe on a hostile page", () => {
  it("a click() that throws gives none, never throws, and never answers clicked", () => {
    setCal(SAVE);
    vi.spyOn(HTMLElement.prototype, "click").mockImplementation(() => {
      throw new Error("Secret Title https://evil.example");
    });
    const r = calClick()(SEL, "save");
    expect(r.s).not.toBe("clicked");
    expect(["none", "disabled"]).toContain(r.s);
    expect(JSON.stringify(r)).not.toMatch(/Secret|evil/);
  });
  it("only a fixed word comes back: the object has the key s and no page text", () => {
    setCal(SAVE + INVITE(`<p>Secret guests: a@evil.example</p>`));
    watchClicks();
    for (const w of ["save", "send"]) {
      const r = calClick()(SEL, w);
      expect(Object.keys(r)).toEqual(["s"]);
      expect(["clicked", "none", "disabled"]).toContain(r.s);
    }
  });
  it("no event dispatch, no focus, no form submit, no clipboard", () => {
    setCal(SAVE + INVITE());
    const spies = [vi.spyOn(EventTarget.prototype, "dispatchEvent"), vi.spyOn(HTMLElement.prototype, "focus"), vi.spyOn(HTMLFormElement.prototype, "requestSubmit"), vi.spyOn(HTMLFormElement.prototype, "submit")];
    watchClicks();
    calClick()(SEL, "save");
    calClick()(SEL, "send");
    for (const s of spies) expect(s).not.toHaveBeenCalled();
  });
});

describe("E5 page.js has exactly one .click( and it is inside calClick", () => {
  const src = readFileSync(join(import.meta.dirname, "..", "..", "..", "chrome-extension", "lib", "page.js"), "utf8");
  const code = src.split("\n").filter((l) => !/^\s*(\/\/|\/\*|\*)/.test(l));
  it("one .click( in the whole file; none of the other forbidden calls", () => {
    expect(code.filter((l) => l.includes(".click(")).length).toBe(1);
    for (const bad of ["requestSubmit", ".submit(", ".focus(", "dispatchEvent", "navigator.clipboard", "execCommand", "KeyboardEvent", "MouseEvent", "chrome."]) {
      expect(code.filter((l) => l.includes(bad)), bad).toEqual([]);
    }
  });
  it("calClick's own source holds that click, and the other exported functions hold none", () => {
    expect(String((page as any).calClick)).toContain(".click(");
    for (const k of Object.keys(page)) {
      const v = (page as any)[k];
      if (typeof v === "function" && k !== "calClick") expect(String(v), k).not.toContain(".click(");
    }
  });
});

// ---------------------------------------------------------------- docsReady
function docsDom(o: { editor?: boolean; frame?: boolean; cursor?: boolean; active?: "frame" | "body" | "other-frame" | "editor" } = {}) {
  const { editor = true, frame = true, cursor = true, active = "frame" } = o;
  (window as any).happyDOM.setURL("https://docs.google.com/document/d/abc_123-x/edit?tab=t.0");
  document.body.innerHTML = `${editor ? `<div id="docs-editor"><div class="kix-appview-editor"><div class="kix-page"></div></div></div>` : `<div id="docs-editor"></div>`}${
    frame ? `<iframe class="docs-texteventtarget-iframe" srcdoc="" tabindex="0"></iframe>` : ""
  }<iframe class="something-else" srcdoc=""></iframe>${cursor ? `<div class="kix-cursor"></div>` : ""}`;
  const pick = { frame: "iframe.docs-texteventtarget-iframe", "other-frame": "iframe.something-else", editor: ".kix-appview-editor", body: "" }[active];
  const el = pick ? (document.querySelector(pick) as HTMLElement | null) : document.body;
  Object.defineProperty(document, "activeElement", { configurable: true, get: () => el ?? document.body });
}
afterEach(() => {
  delete (document as any).activeElement;
});

describe("E3 docsReady (spike Y2)", () => {
  it("SEL carries the Docs selectors and the function survives being rebuilt", () => {
    expect(typeof docsReady()).toBe("function");
  });
  it("editor present, active element is the text-event iframe, cursor present: true (a real boolean)", () => {
    docsDom();
    expect(docsReady()(SEL)).toBe(true);
  });
  it("any one of the three missing: false", () => {
    docsDom({ editor: false });
    expect(docsReady()(SEL), "no .kix-appview-editor").toBe(false);
    docsDom({ cursor: false });
    expect(docsReady()(SEL), "no .kix-cursor").toBe(false);
    docsDom({ frame: false, active: "body" });
    expect(docsReady()(SEL), "no text-event iframe").toBe(false);
  });
  it("focus elsewhere (body, another iframe, the editor div): false", () => {
    for (const active of ["body", "other-frame", "editor"] as const) {
      docsDom({ active });
      expect(docsReady()(SEL), active).toBe(false);
    }
  });
  it("the editor marker must sit inside #docs-editor", () => {
    docsDom();
    document.querySelector("#docs-editor .kix-appview-editor")!.remove();
    document.body.insertAdjacentHTML("beforeend", `<div class="kix-appview-editor"></div>`);
    expect(docsReady()(SEL)).toBe(false);
  });
  it("does not click, focus, dispatch or throw; on a page with nothing it is false", () => {
    docsDom();
    const spies = [vi.spyOn(HTMLElement.prototype, "click"), vi.spyOn(HTMLElement.prototype, "focus"), vi.spyOn(EventTarget.prototype, "dispatchEvent")];
    expect(docsReady()(SEL)).toBe(true);
    for (const s of spies) expect(s).not.toHaveBeenCalled();
    vi.restoreAllMocks();
    document.body.innerHTML = "";
    delete (document as any).activeElement;
    expect(docsReady()(SEL)).toBe(false);
  });
});
