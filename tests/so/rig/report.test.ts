// SPDX-License-Identifier: FSL-1.1-MIT
// Rig R7: run-report formatting. Integers only; OS recorded; nothing but allowlisted fields can reach the file.
import { describe, expect, it } from "vitest";
import { compareRuns, formatReport, permille, validateRun } from "../../../scripts/rig/lib/report.mjs";

const run = () => ({
  date: "2026-12-07",
  step: 6,
  os: "macOS 26.5.1 arm64",
  label: "debug/CfT/typed",
  rows: [
    { row: "F2", id: "yt-play", tag: "AUTO", result: "PASS", ms: 2210, check: "yt_playing" },
    { row: "F5", result: "FAIL", note: "title mismatch" },
    { row: "V1", result: "PASS", runs: 10, passes: 9, ms: 2870 },
    { row: "F8", result: "INCONCLUSIVE", note: "gemini 503 twice" },
    { row: "F0", result: "SKIP", tag: "SPOT" },
  ],
});

describe("formatReport", () => {
  it("writes a header with date, step, OS and label", () => {
    const md = formatReport(run());
    expect(md).toContain("# Rig run 2026-12-07, step 6");
    expect(md).toContain("- OS: macOS 26.5.1 arm64");
    expect(md).toContain("- Label: debug/CfT/typed");
  });
  it("counts results", () => {
    expect(formatReport(run())).toContain("- Rows: 5 (PASS 2, FAIL 1, INCONCLUSIVE 1, SKIP 1)");
  });
  it("writes one table row per row, integers as given", () => {
    const md = formatReport(run());
    expect(md).toContain("| F2 | yt-play | AUTO | PASS |  |  | 2210 | yt_playing |  |");
    expect(md).toContain("| V1 |  |  | PASS | 10 | 9 | 2870 |  |  |");
    expect(md.trimEnd().split("\n").filter((l) => l.startsWith("| ")).length).toBe(1 + 5);
  });
  it("is deterministic", () => {
    expect(formatReport(run())).toBe(formatReport(run()));
  });
  it("escapes pipes so a note cannot break the table", () => {
    const r = run();
    r.rows[1].note = "a|b";
    expect(formatReport(r)).toContain("a/b");
  });
});

describe("validateRun", () => {
  it("rejects a missing or malformed OS (every result records the OS)", () => {
    for (const os of [undefined, "", "mac", "Windows 11", "macOS"]) {
      const r: any = run();
      r.os = os;
      expect(() => validateRun(r), String(os)).toThrow(/os/);
    }
  });
  it("accepts macOS with and without arch", () => {
    for (const os of ["macOS 26", "macOS 26.5", "macOS 26.5.1 arm64"]) {
      const r = run();
      r.os = os;
      expect(() => validateRun(r)).not.toThrow();
    }
  });
  it("rejects non-integer numbers", () => {
    for (const bad of [2.5, "2210", -1, NaN, Infinity]) {
      const r: any = run();
      r.rows[0].ms = bad;
      expect(() => validateRun(r), String(bad)).toThrow(/ms/);
    }
  });
  it("rejects any field outside the allowlist (no page text, clipboard text, urls, titles)", () => {
    for (const k of ["text", "pageText", "clipboard", "url", "title", "transcript", "key", "screenshot", "phrase"]) {
      const r: any = run();
      r.rows[0][k] = "x";
      expect(() => validateRun(r), k).toThrow(/not allowed/);
    }
  });
  it("rejects a multi-line or long note", () => {
    const r: any = run();
    r.rows[0].note = "a\nb";
    expect(() => validateRun(r)).toThrow(/note/);
    r.rows[0].note = "x".repeat(121);
    expect(() => validateRun(r)).toThrow(/note/);
    r.rows[0].note = "x".repeat(120);
    expect(() => validateRun(r)).not.toThrow();
  });
  it("rejects an unknown result, a bad date and a missing label", () => {
    let r: any = run();
    r.rows[0].result = "OK";
    expect(() => validateRun(r)).toThrow(/result/);
    r = run();
    r.date = "07/12/2026";
    expect(() => validateRun(r)).toThrow(/date/);
    r = run();
    delete r.label;
    expect(() => validateRun(r)).toThrow(/label/);
  });
});

describe("compareRuns (done-when 1: twice, same verdict)", () => {
  it("same verdicts", () => expect(compareRuns(run(), run())).toEqual({ same: true, diffs: [] }));
  it("ignores timing differences", () => {
    const b = run();
    b.rows[0].ms = 9999;
    expect(compareRuns(run(), b).same).toBe(true);
  });
  it("reports a changed verdict and a missing row", () => {
    const b = run();
    b.rows[0].result = "FAIL";
    b.rows.pop();
    const r = compareRuns(run(), b);
    expect(r.same).toBe(false);
    expect(r.diffs).toContain("F2: PASS then FAIL");
    expect(r.diffs).toContain("F0: missing in second run");
  });
});

describe("permille", () => {
  it("is an integer", () => {
    expect(permille(1, 3)).toBe(333);
    expect(permille(0, 10)).toBe(0);
    expect(permille(10, 10)).toBe(1000);
  });
  it("rejects bad input", () => {
    expect(() => permille(1, 0)).toThrow();
    expect(() => permille(1.5, 3)).toThrow();
    expect(() => permille(-1, 3)).toThrow();
  });
});
