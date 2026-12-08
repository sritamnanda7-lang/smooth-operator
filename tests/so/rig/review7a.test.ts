// SPDX-License-Identifier: FSL-1.1-MIT
// Rig step 7a review fixes (SF1-SF7 + nits): saved-event cleanup guards, log-check counting and rotation, idle hook.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { chipIsOurs, resolveCleanupDate, timeMatches, titleMatches, validateDeleteParams } from "../../../scripts/rig/lib/savedevent.mjs";
import { logSince, verdict } from "../../../scripts/rig/lib/logcheck.mjs";
import { CLEANUP_TITLES, validateSuite } from "../../../scripts/rig/lib/suite.mjs";

const RIG = join(import.meta.dirname, "..", "..", "..", "scripts", "rig");
const read = (...p: string[]) => readFileSync(join(RIG, ...p), "utf8");
const T = ["Review", "Sync", "Dentist"];

describe("SF3 resolveCleanupDate copies ops.rs resolve_date", () => {
  // 2026-12-08 is a Tuesday.
  const at = (h: number, m = 0) => new Date(2026, 11, 8, h, m, 0);
  it("dayOffset counts from today, across a month end", () => {
    expect(resolveCleanupDate({ dayOffset: 1, time: "15:00" }, at(9))).toEqual({ y: 2026, m: 12, d: 9 });
    expect(resolveCleanupDate({ dayOffset: 0, time: "15:00" }, at(9))).toEqual({ y: 2026, m: 12, d: 8 });
    expect(resolveCleanupDate({ dayOffset: 24, time: "15:00" }, at(9))).toEqual({ y: 2027, m: 1, d: 1 });
  });
  it("same weekday is today only while the time is still ahead", () => {
    expect(resolveCleanupDate({ weekday: "tuesday", time: "10:00" }, at(9))).toEqual({ y: 2026, m: 12, d: 8 });
    expect(resolveCleanupDate({ weekday: "tuesday", time: "10:00" }, at(10, 0))).toEqual({ y: 2026, m: 12, d: 15 }); // equal = passed (<= now)
    expect(resolveCleanupDate({ weekday: "tuesday", time: "10:00" }, at(11))).toEqual({ y: 2026, m: 12, d: 15 });
  });
  it("other weekdays are the next occurrence", () => {
    expect(resolveCleanupDate({ weekday: "friday", time: "10:00" }, at(23))).toEqual({ y: 2026, m: 12, d: 11 });
    expect(resolveCleanupDate({ weekday: "monday", time: "10:00" }, at(9))).toEqual({ y: 2026, m: 12, d: 14 });
    expect(resolveCleanupDate({ weekday: "Friday", time: "10:00" }, at(9))).toEqual({ y: 2026, m: 12, d: 11 });
  });
  it("refuses bad input", () => {
    expect(resolveCleanupDate({ weekday: "someday", time: "10:00" }, at(9))).toBeNull();
    expect(resolveCleanupDate({ dayOffset: 1, time: "25:00" }, at(9))).toBeNull();
    expect(resolveCleanupDate({ time: "10:00" }, at(9))).toBeNull();
    expect(resolveCleanupDate({ dayOffset: 1, weekday: "friday", time: "10:00" }, at(9))).toBeNull();
  });
});

describe("SF1 anchored title and required start time", () => {
  it("title is exact (trimmed, case-sensitive) or followed by a comma", () => {
    for (const p of ["Review", "  Review ", "Review, 3pm to 4pm"]) expect(titleMatches(p, "Review"), p).toBe(true);
    for (const p of ["Code review prep", "Review prep", "review", "Reviews", "Pre-Review", "Review 2"]) expect(titleMatches(p, "Review"), p).toBe(false);
  });
  it("time is tolerant of 12h and 24h display but required", () => {
    for (const t of ["3pm to 4pm", "3:00pm", "3 – 4pm", "15:00 – 16:00", "Review, 3 PM"]) expect(timeMatches(t, "15:00"), t).toBe(true);
    for (const t of ["10am", "3am", "3:30pm", "13:00", "Review", "", "pm"]) expect(timeMatches(t, "15:00"), t).toBe(false);
    expect(timeMatches("10am to 11am", "10:00")).toBe(true);
    expect(timeMatches("3:30pm", "15:30")).toBe(true);
    expect(timeMatches("12pm", "12:00")).toBe(true);
    expect(timeMatches("12am", "00:00")).toBe(true);
    expect(timeMatches("10:30am", "10:00")).toBe(false);
  });
  it("a chip is ours only with the exact title AND the time", () => {
    expect(chipIsOurs(["Review", "3pm to 4pm"], "Review", "15:00")).toBe(true);
    expect(chipIsOurs(["Review, 3pm to 4pm"], "Review", "15:00")).toBe(true);
    expect(chipIsOurs(["Code review prep", "3pm to 4pm"], "Review", "15:00")).toBe(false);
    expect(chipIsOurs(["Review", "9am to 10am"], "Review", "15:00")).toBe(false);
    expect(chipIsOurs(["Review"], "Review", "")).toBe(false);
  });
  const now = new Date(2026, 11, 8);
  const ok = { y: 2026, m: 12, d: 9, title: "Review", time: "15:00", savedSeen: true };
  it("validateDeleteParams: needs savedSeen:true, listed title, sane date and time", () => {
    expect(validateDeleteParams(ok, T, now)).toBeNull();
    expect(validateDeleteParams({ ...ok, savedSeen: undefined }, T, now)).toBe("not_seen_saved");
    expect(validateDeleteParams({ ...ok, savedSeen: "true" }, T, now)).toBe("not_seen_saved");
    expect(validateDeleteParams({ ...ok, savedSeen: false }, T, now)).toBe("not_seen_saved");
  });
  it("SF7 bad_params: title off the list, non-integer or out-of-range date, bad time", () => {
    for (const bad of [{ title: "Code review prep" }, { title: "" }, { y: 2026.5 }, { y: "2026" }, { m: 0 }, { m: 13 }, { d: 0 }, { d: 32 }, { y: 2024 }, { y: 2028 }, { time: "3pm" }, { time: undefined }, { m: null }]) {
      expect(validateDeleteParams({ ...ok, ...bad }, T, now), JSON.stringify(bad)).toBe("bad_params");
    }
    expect(validateDeleteParams(null, T, now)).toBe("bad_params");
  });
  it("cleanup.mjs uses them, refuses zero chips as inconclusive and checks the day url", () => {
    const c = read("checks", "cleanup.mjs");
    expect(c).toContain("validateDeleteParams(");
    expect(c).toContain("chipIsOurs(");
    expect(c).not.toMatch(/hasText: title/);
    const del = c.split("async function deleteSavedEvent")[1].split("export async function runOp")[0];
    expect(del).toMatch(/r\\\/day\\\//); // url path check
    expect(del).toMatch(/nothing_to_delete/);
    expect(del).toMatch(/inconclusive: true, code: "nothing_to_delete"/);
    expect(del).not.toMatch(/pass: true, code: "nothing_to_delete"/);
  });
  it("README documents the runner flow (res=24 seen, savedSeen, resolveCleanupDate)", () => {
    const r = read("README.md");
    expect(r).toContain("savedSeen");
    expect(r).toContain("resolveCleanupDate");
    expect(r).toMatch(/res=24/);
  });
});

describe("SF7 lint-style static promises", () => {
  const c = read("checks", "cleanup.mjs");
  it("confirmTestAccount precedes deleteSavedEvent( in runOp", () => {
    const run = c.split("export async function runOp")[1];
    expect(run.indexOf("confirmTestAccount(")).toBeGreaterThan(-1);
    expect(run.indexOf("confirmTestAccount(")).toBeLessThan(run.indexOf("deleteSavedEvent(context"));
  });
  it("TEST_TITLES equals CLEANUP_TITLES", () => {
    const m = /export const TEST_TITLES = (\[[^\]]*\])/.exec(c);
    expect(m).not.toBeNull();
    expect(JSON.parse(m![1])).toEqual(CLEANUP_TITLES);
  });
  it("the suite's event_saved rows give a start time in HH:MM", () => {
    const suite = JSON.parse(read("suites", "step7a.json"));
    const rows = suite.rows.filter((r: { cleanup?: string }) => r.cleanup === "event_saved");
    expect(rows.length).toBeGreaterThan(0);
    for (const r of rows) for (const cp of [r.cleanupParams, ...(r.perPhrase ?? []).map((p: { cleanupParams?: object }) => p.cleanupParams)].filter(Boolean)) expect(cp.time, r.row).toMatch(/^\d\d:\d\d$/);
    const base = { version: 1, suite: "t", step: 7 };
    const row = (cp: object) => ({ ...base, rows: [{ row: "F5", tag: "AUTO", brain: "fake", phrase: "x", cleanup: "event_saved", cleanupParams: cp, timeoutMs: 5000 }] });
    expect(validateSuite(row({ title: "Review", dayOffset: 1, time: "15:00" })).join()).toBe("");
    expect(validateSuite(row({ title: "Review", dayOffset: 1 })).join()).toMatch(/time/);
    expect(validateSuite(row({ title: "Review", dayOffset: 1, time: "3pm" })).join()).toMatch(/time/);
  });
});

describe("SF4 logSince slices raw lines first (wc -l counting)", () => {
  it("blank lines count toward sinceLine", () => {
    expect(logSince("a\n\nb\nc\n", 2)).toEqual(["b", "c"]);
    expect(logSince("a\n\nb\nc\n", 1)).toEqual(["b", "c"]);
    expect(logSince("a\n\nb\nc\n", 0)).toEqual(["a", "b", "c"]);
  });
});

describe("SF5 inconclusive log verdicts", () => {
  const log = "x\ny\nexec outcome=1 op=1 res=24 ms=1 retries=0\n";
  it("sinceLine beyond the file is inconclusive, equal to the count is not", () => {
    for (const id of ["log_clean", "no_brain_line", "exec_res"]) {
      const r = verdict(id, { log }, { sinceLine: 9, res: 24 });
      expect(r.pass, id).toBe(false);
      expect(r.inconclusive, id).toBe(true);
      expect(r.code, id).toBe("since_beyond_end");
    }
    expect(verdict("exec_res", { log }, { sinceLine: 2, res: 24 }).pass).toBe(true);
  });
  it("M6 / M3 do not pass on empty data", () => {
    for (const id of ["log_clean", "no_brain_line"]) {
      for (const l of ["", "\n\n", log]) {
        const r = verdict(id, { log: l }, { sinceLine: l === log ? 3 : 0 });
        expect(r.pass, id + JSON.stringify(l)).toBe(false);
        expect(r.inconclusive, id).toBe(true);
        expect(r.code, id).toBe("no_data");
      }
    }
  });
  it("a rotated log (inode changed or file shrank vs the mark) is inconclusive", () => {
    const same = verdict("no_brain_line", { log, ino: 5, size: 100 }, { sinceLine: 0, ino: 5, size: 100 });
    expect(same.pass).toBe(true);
    for (const meta of [{ ino: 6, size: 100 }, { ino: 5, size: 50 }]) {
      const r = verdict("no_brain_line", { log, ...meta }, { sinceLine: 0, ino: 5, size: 100 });
      expect(r.pass).toBe(false);
      expect(r.inconclusive).toBe(true);
      expect(r.code).toBe("rotated");
    }
  });
  it("activity checks are unaffected", () => {
    expect(verdict("activity_has", { activity: '{"ts":1700000000,"ev":8,"task":1,"act":1,"op":1,"res":1}\n' }, { evs: [8] }).pass).toBe(true);
  });
  it("log-check.mjs exits 3 on inconclusive and passes the mark; run.sh can print it", () => {
    const c = read("log-check.mjs");
    expect(c).toMatch(/inconclusive/);
    expect(c).toMatch(/statSync\(file\)\.ino/);
    expect(read("run.sh")).toMatch(/logmark\)/);
  });
});

describe("nits", () => {
  it("cal_saved compares inside evaluate and returns no chip text", () => {
    const c = read("checks", "cal_saved.mjs");
    expect(c).toMatch(/evaluate\(\s*\(?titleArg\)?\s*=>/);
    expect(c).not.toMatch(/texts\.some/);
  });
  it("cleanup date ranges are enforced in the CLI path", () => {
    expect(read("checks", "cleanup.mjs")).toContain("validateDeleteParams(");
  });
  it("idle-hook wait is 1..999 and suite hook state is after_task / approval_pending only", () => {
    expect(read("idle-hook.sh")).toContain("^[1-9][0-9]{0,2}$");
    const base = { version: 1, suite: "t", step: 7 };
    const one = (state: string) => validateSuite({ ...base, rows: [{ row: "M8", tag: "AUTO", brain: "fake", phrase: "fake play", checks: [], hooks: [{ id: "idle_ram", state, afterPhrase: 0, waitS: 60 }], timeoutMs: 5000 }] }).join();
    expect(one("after_task")).toBe("");
    expect(one("approval_pending")).toBe("");
    expect(one("whenever")).toMatch(/state/);
  });
  it("F7 pattern accepts res=10 or 11 (playing or ad) with a word boundary; M2 waits for the stop outcome (res=47)", () => {
    const s = JSON.parse(read("suites", "step7a.json"));
    const row = (id: string) => s.rows.find((r: { row: string }) => r.row === id);
    expect(row("F7").patterns).toEqual(["res=1[01]\\b"]);
    expect(row("M2").patterns[1]).toBe("res=47\\b");
  });
  it("run.sh redirects stderr before the input redirect", () => {
    const r = read("run.sh");
    expect(r).not.toMatch(/wc -l < "\$LOG_FILE" 2>\/dev\/null/);
  });
});

describe("SF6 M8 counts the webview", () => {
  it("idle-ram.sh has an attach mode that counts all WebKit helpers, and the hook uses it and checks they were counted", () => {
    expect(read("..", "idle-ram.sh")).toContain("SO_WEBKIT_ALL");
    const h = read("idle-hook.sh");
    expect(h).toContain("SO_WEBKIT_ALL=1");
    expect(h).toMatch(/WebKit/);
    expect(read("README.md")).toMatch(/SO_WEBKIT_ALL/);
  });
});
