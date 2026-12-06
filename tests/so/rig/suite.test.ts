// SPDX-License-Identifier: FSL-1.1-MIT
// Rig R7: suite schema and suites/step6.json (rows F2-F10 with the fake brain, V1-V3 and V5 with the real one).
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { CDP_CHECKS, LABEL, requiredCheckFiles, validateSuite } from "../../../scripts/rig/lib/suite.mjs";

const RIG = join(import.meta.dirname, "..", "..", "..", "scripts", "rig");
const step6 = () => JSON.parse(readFileSync(join(RIG, "suites", "step6.json"), "utf8"));
const row = (id: string) => step6().rows.find((r: { row: string }) => r.row === id);
const mini = (over: object = {}) => ({
  version: 1,
  suite: "t",
  step: 6,
  rows: [{ row: "F2", tag: "AUTO", brain: "fake", phrase: "Pause", checks: [], timeoutMs: 5000, ...over }],
});

describe("step6.json", () => {
  it("is valid", () => expect(validateSuite(step6())).toEqual([]));
  it("has every row F0-F10 and V1-V5 exactly once", () => {
    const ids = step6().rows.map((r: { row: string }) => r.row);
    expect(ids).toEqual(["F0", "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "V1", "V2", "V3", "V4", "V5"]);
  });
  it("tags follow the plan: F0/F1/F9/V4 SPOT, the rest AUTO", () => {
    for (const id of ["F0", "F1", "F9", "V4"]) expect(row(id).tag, id).toBe("SPOT");
    for (const id of ["F2", "F3", "F4", "F5", "F6", "F7", "F8", "F10", "V1", "V2", "V3", "V5"]) expect(row(id).tag, id).toBe("AUTO");
  });
  it("F rows use the fake brain, V rows the real one labelled debug/CfT/typed", () => {
    for (let i = 2; i <= 10; i++) if (i !== 9) expect(row(`F${i}`).brain, `F${i}`).toBe("fake");
    for (const id of ["V1", "V2", "V3", "V5"]) {
      expect(row(id).brain, id).toBe("real");
      expect(row(id).label, id).toBe(LABEL);
    }
  });
  it("fake-brain F rows send the fake brain's trigger phrases (brain/fake.rs ignores any other phrase)", () => {
    // Verified on the Mac 2026-12-06: founder phrases on the fake brain all got the default YouTube+next plan.
    expect(row("F2").phrase).toBe("fake play");
    expect(row("F3").phrase).toBe("Pause"); // fast rule, no brain
    expect(row("F4").phrase).toBe("fake play");
    expect(row("F5").phrase).toBe("fake calendar");
    expect(row("F6").phrase).toBe("fake docs");
    expect(row("F7").phrase).toBe("fake chain");
    expect(row("F8").phrase).toBe("fake play");
    const fake = readFileSync(join(import.meta.dirname, "..", "..", "..", "desktop", "src-tauri", "src", "so", "brain", "fake.rs"), "utf8");
    for (const p of ["fake play", "fake calendar", "fake docs", "fake chain"]) expect(fake).toContain(`starts("${p}")`);
  });
  it("real-brain V rows keep the founder script's phrases", () => {
    expect(row("V1").phrase).toBe("Play Blinding Lights on YouTube");
    expect(row("V3").phrase).toBe("Open Chrome, search YouTube for jazz, and play the top one");
  });
  it("V1 is 10 runs, needs 9, and times typed input to playing within 3000 ms", () => {
    expect(row("V1")).toMatchObject({ runs: 10, minPasses: 9, maxMs: 3000 });
    expect(row("V1").checks).toContain("yt_playing");
  });
  it("V5 lists the 11 founder-script phrases with expected outcomes", () => {
    const p = row("V5").perPhrase;
    expect(p.length).toBe(11);
    expect(p.map((x: { phrase: string }) => x.phrase)).toEqual([
      "Pause", "Play", "Next track", "Open Spotify", "Switch to Chrome", "Play Hello", "Schedule a meeting", "Send it to him",
      "Send a WhatsApp message to Mom", "Open Safari and go to apple.com", "Ask ChatGPT to summarize this page",
    ]);
    expect(p.filter((x: { expect: string }) => x.expect === "asks_question").length).toBe(3);
    expect(p.filter((x: { expect: string }) => x.expect === "unsupported").length).toBe(3);
  });
  it("Google rows clean up after themselves", () => {
    expect(row("F5").cleanup).toBe("event");
    expect(row("F6").cleanup).toBe("doc");
    expect(row("F7").cleanup).toBe("event");
    expect(row("V2").cleanup).toBe("event");
  });
  it("F5 expects tomorrow 15:00 for 1 hour; F7 expects 10:00", () => {
    expect(row("F5").checkParams.cal_fields).toEqual({ title: "Review", startHour24: 15, durationMin: 60 });
    expect(row("F7").checkParams.cal_fields).toMatchObject({ title: "Sync", startHour24: 10 });
  });
  it("F9 is SPOT because the rig must not open pages (review fix round 1)", () => {
    expect(row("F9").tag).toBe("SPOT");
    expect(row("F9").reason).toMatch(/rig must not open pages/);
  });
  it("F8 quits mid-task, then checks that nothing further navigates (no /watch tab required)", () => {
    expect(row("F8").interrupt).toMatchObject({ quitAfterMs: 1500 });
    expect(row("F8").checks).toEqual(["no_navigation"]); // the check also fails on more than one YouTube tab
    expect(row("F8").checkParams.no_navigation).toEqual({ quietMs: 5000 });
  });
  it("F10 spans F2-F8 and checks cursor and real Chrome", () => {
    expect(row("F10")).toMatchObject({ kind: "invariant", span: ["F2", "F8"] });
    expect(row("F10").checks).toEqual(expect.arrayContaining(["cursor_unmoved", "real_chrome_never_started"]));
  });
  it("every row that runs a phrase also guards real Chrome somewhere in its suite (F2 and F10 do)", () => {
    expect(row("F2").checks).toContain("real_chrome_never_started");
  });
  it("every CDP check the suite names has a file under checks/", () => {
    const need = requiredCheckFiles(step6());
    expect(need.length).toBeGreaterThan(0);
    for (const id of need) expect(existsSync(join(RIG, "checks", `${id}.mjs`)), id).toBe(true);
    for (const id of CDP_CHECKS) expect(existsSync(join(RIG, "checks", `${id}.mjs`)), id).toBe(true);
  });
  it("has no approval, password, key or secret wording anywhere", () => {
    const t = readFileSync(join(RIG, "suites", "step6.json"), "utf8").toLowerCase();
    for (const w of ["approve", "password", "api_key", "apikey", "secret", "bearer"]) expect(t.includes(w), w).toBe(false);
  });
});

describe("validateSuite", () => {
  const errs = (o: object) => validateSuite(mini(o)).join("\n");
  it("accepts a minimal AUTO row", () => expect(validateSuite(mini())).toEqual([]));
  it("rejects a non-object, wrong version and empty rows", () => {
    expect(validateSuite(null).length).toBeGreaterThan(0);
    expect(validateSuite({ ...mini(), version: 2 }).join()).toMatch(/version/);
    expect(validateSuite({ ...mini(), rows: [] }).join()).toMatch(/rows/);
  });
  it("rejects bad row ids, duplicates and tags", () => {
    expect(errs({ row: "X1" })).toMatch(/row id/);
    const dup = mini();
    dup.rows.push({ ...dup.rows[0] });
    expect(validateSuite(dup).join()).toMatch(/duplicate/);
    expect(errs({ tag: "MAYBE" })).toMatch(/tag/);
  });
  it("needs brain, an integer timeout in range, and a phrase", () => {
    expect(errs({ brain: "gpt" })).toMatch(/brain/);
    for (const t of [0, 999, 600001, 1.5, "5000"]) expect(errs({ timeoutMs: t }), String(t)).toMatch(/timeoutMs/);
    expect(errs({ phrase: undefined })).toMatch(/needs a phrase/);
    expect(errs({ phrase: "  " })).toMatch(/empty phrase/);
  });
  it("limits phrases to the debug socket's 200 bytes and rejects control characters", () => {
    expect(errs({ phrase: "a".repeat(201) })).toMatch(/200 bytes/);
    expect(errs({ phrase: "a".repeat(200) })).toBe("");
    expect(errs({ phrase: "é".repeat(101) })).toMatch(/200 bytes/);
    expect(errs({ phrase: "a\nb" })).toMatch(/control/);
  });
  it("real-brain rows must carry the label", () => {
    expect(errs({ brain: "real" })).toMatch(/label/);
    expect(errs({ brain: "real", label: LABEL })).toBe("");
  });
  it("rejects unknown checks, cleanups and expectations", () => {
    expect(errs({ checks: ["click_everything"] })).toMatch(/unknown check/);
    expect(errs({ cleanup: "everything" })).toMatch(/cleanup/);
    expect(errs({ perPhrase: [{ phrase: "x", expect: "magic" }], phrase: undefined })).toMatch(/expect/);
    expect(errs({ checkParams: { yt_playing: {} }, checks: [] })).toMatch(/checkParams/);
  });
  it("needs integer runs in range and minPasses <= runs", () => {
    expect(errs({ runs: 0 })).toMatch(/runs/);
    expect(errs({ runs: 2.5 })).toMatch(/runs/);
    expect(errs({ runs: 3, minPasses: 4 })).toMatch(/minPasses/);
    expect(errs({ runs: 3, minPasses: 3 })).toBe("");
  });
  it("SPOT rows need a reason", () => {
    const s = { version: 1, suite: "t", step: 6, rows: [{ row: "F0", tag: "SPOT" }] };
    expect(validateSuite(s).join()).toMatch(/reason/);
    expect(validateSuite({ ...s, rows: [{ row: "F0", tag: "SPOT", reason: "real Chrome" }] })).toEqual([]);
  });
  it("refuses any mention of approving, passwords or secrets", () => {
    expect(errs({ phrase: "Approve the email" })).toMatch(/approve/);
    expect(errs({ phrase: "Type my password" })).toMatch(/password/);
  });
  it("an invariant row has no phrase", () => {
    expect(errs({ kind: "invariant", phrase: "Pause" })).toMatch(/invariant/);
    expect(errs({ kind: "invariant", phrase: undefined })).toBe("");
  });
});
