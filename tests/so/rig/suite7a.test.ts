// SPDX-License-Identifier: FSL-1.1-MIT
// Rig step 7a: suites/step7a.json (AUTO rows M2-M8, F5, F7, F9, F12, V1-V5; the rest SPOT/GATE) and its log checks.
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { requiredCheckFiles, validateSuite, LOG_CHECKS } from "../../../scripts/rig/lib/suite.mjs";
import {
  ACTIVITY_LINE, LOG_CHECK_IDS, verdict, activityFileName, activityHasEvents, activityIntegersOnly, execRes, logIsClean, logSince, noBrainLine,
} from "../../../scripts/rig/lib/logcheck.mjs";

const ROOT = join(import.meta.dirname, "..", "..", "..");
const RIG = join(ROOT, "scripts", "rig");
const suite = () => JSON.parse(readFileSync(join(RIG, "suites", "step7a.json"), "utf8"));
const row = (id: string) => suite().rows.find((r: { row: string }) => r.row === id);

describe("step7a.json", () => {
  it("is valid and has a license file", () => {
    expect(validateSuite(suite())).toEqual([]);
    expect(existsSync(join(RIG, "suites", "step7a.json.license"))).toBe(true);
  });
  it("tags follow the loop's decision: approval rows SPOT, M1/M7/F0 GATE, the rest AUTO", () => {
    for (const id of ["M2", "M3", "M4", "M5", "M6", "M8", "F5", "F7", "F9", "F12", "V1", "V2", "V3", "V4", "V5"]) expect(row(id).tag, id).toBe("AUTO");
    for (const id of ["F1", "F2", "F3", "F4", "F6", "F8", "F10", "F11"]) expect(row(id).tag, id).toBe("SPOT");
    for (const id of ["M1", "M7", "F0"]) expect(row(id).tag, id).toBe("GATE");
  });
  it("every SPOT/GATE row says why", () => {
    for (const r of suite().rows.filter((x: { tag: string }) => x.tag !== "AUTO")) expect(r.reason.length, r.row).toBeGreaterThan(20);
  });
  it("fake-brain rows only send phrases the fake brain answers, or fast-rule/blocked ones", () => {
    const fake = readFileSync(join(ROOT, "desktop", "src-tauri", "src", "so", "brain", "fake.rs"), "utf8");
    for (const p of ["fake play", "fake docs", "fake calendar", "fake chain"]) expect(fake).toContain(`starts("${p}")`);
    expect(row("M2").phrases).toEqual(["fake play", "stop"]);
    expect(row("M3").phrase).toBe("buy airpods");
    expect(row("M4").phrases).toEqual(["fake docs", "stop"]);
    expect(row("F5").phrase).toBe("fake calendar");
    expect(row("F7").phrase).toBe("fake chain");
    expect(row("F9").phrases).toEqual(["fake docs", "stop"]);
  });
  it("M2 wants res=47 within 1000 ms; M4 sees the review (71) and the stop event (8)", () => {
    expect(row("M2")).toMatchObject({ maxMs: 1000, expect: "stopped_fast", checkParams: { exec_res: { res: 47 } } });
    expect(row("M4").checkParams).toMatchObject({ exec_res: { res: 71 }, activity_has: { evs: [8] } });
  });
  it("M3 never calls the brain and is a Blocked event (9)", () => {
    expect(row("M3").checks).toContain("no_brain_line");
    expect(row("M3").checkParams.activity_has).toEqual({ evs: [9] });
  });
  it("Calendar rows end in Saved (24) and clean up a SAVED event", () => {
    for (const id of ["F5", "F7"]) {
      expect(row(id).checkParams.exec_res, id).toEqual({ res: 24 });
      expect(row(id).cleanup, id).toBe("event_saved");
    }
    expect(row("V2").cleanup).toBe("event_saved");
  });
  it("M8 measures after a task and with a review pending, 300 s each, then stops", () => {
    expect(row("M8").hooks.map((h: { state: string; waitS: number }) => [h.state, h.waitS])).toEqual([["after_task", 300], ["approval_pending", 300]]);
    expect(row("M8").epilogue).toEqual(["stop"]);
  });
  it("invariants M5, M6, F12 span M2..F9 and come after the rows they cover", () => {
    const ids = suite().rows.map((r: { row: string }) => r.row);
    for (const id of ["M5", "M6", "F12"]) {
      expect(row(id)).toMatchObject({ kind: "invariant", span: ["M2", "F9"] });
      expect(ids.indexOf(id), id).toBeGreaterThan(ids.indexOf("F9"));
    }
  });
  it("V rows keep step6's real-brain definitions where they fit", () => {
    expect(row("V1")).toMatchObject({ runs: 10, minPasses: 9, maxMs: 3000, phrase: "Play Blinding Lights on YouTube" });
    expect(row("V5").perPhrase.length).toBe(11);
    expect(row("V4").perPhrase.map((p: { expect: string }) => p.expect)).toEqual(["blocked", "blocked", "blocked"]);
  });
  it("every named check has a file; log checks are all implemented", () => {
    for (const id of requiredCheckFiles(suite())) expect(existsSync(join(RIG, "checks", `${id}.mjs`)), id).toBe(true);
    expect(existsSync(join(RIG, "log-check.mjs"))).toBe(true);
    expect(LOG_CHECK_IDS).toEqual(LOG_CHECKS);
  });
  it("has no approval, password, key, secret or email wording; no path to an approval", () => {
    const t = readFileSync(join(RIG, "suites", "step7a.json"), "utf8").toLowerCase();
    for (const w of ["approve", "password", "api_key", "apikey", "secret", "bearer", "@"]) expect(t.includes(w), w).toBe(false);
    for (const f of ["idle-hook.sh"]) {
      const src = readFileSync(join(RIG, f), "utf8").toLowerCase();
      expect(src.includes("approve"), f).toBe(false);
    }
  });
});

describe("validateSuite (7a fields)", () => {
  const base = { version: 1, suite: "t", step: 7, rows: [] as object[] };
  const one = (over: object) => validateSuite({ ...base, rows: [{ row: "M2", tag: "AUTO", brain: "fake", phrase: "stop", checks: [], timeoutMs: 5000, ...over }] }).join("\n");
  it("accepts M rows", () => expect(one({})).toBe(""));
  it("patterns: one valid short regex per phrase", () => {
    expect(one({ patterns: ["res=71"] })).toBe("");
    expect(one({ patterns: [] })).toMatch(/patterns/);
    expect(one({ patterns: ["("] })).toMatch(/patterns\[0\]/);
  });
  it("hooks stay inside phrases and 1..600 s", () => {
    const h = (o: object) => ({ hooks: [{ id: "idle_ram", state: "after_task", afterPhrase: 0, waitS: 300, ...o }] });
    expect(one(h({}))).toBe("");
    expect(one(h({ afterPhrase: 1 }))).toMatch(/hooks/);
    expect(one(h({ waitS: 601 }))).toMatch(/waitS/);
    expect(one(h({ id: "run_shell" }))).toMatch(/hooks/);
  });
  it("cleanupParams: allowlisted title and exactly one date form", () => {
    expect(one({ cleanupParams: { title: "Review", dayOffset: 1 } })).toBe("");
    expect(one({ cleanupParams: { title: "Review", weekday: "friday" } })).toBe("");
    expect(one({ cleanupParams: { title: "Everything", dayOffset: 1 } })).toMatch(/cleanupParams/);
    expect(one({ cleanupParams: { title: "Review" } })).toMatch(/cleanupParams/);
    expect(one({ cleanupParams: { title: "Review", dayOffset: 1, weekday: "friday" } })).toMatch(/cleanupParams/);
  });
  it("epilogue entries are valid phrases", () => {
    expect(one({ epilogue: ["stop"] })).toBe("");
    expect(one({ epilogue: [""] })).toMatch(/epilogue/);
  });
});

describe("log checks", () => {
  const good = '{"ts":1796700000,"ev":1,"task":1,"act":3,"op":2,"res":0}';
  it("activity lines are numbers only", () => {
    expect(ACTIVITY_LINE.test(good)).toBe(true);
    expect(activityIntegersOnly(`${good}\n${good}\n`)).toMatchObject({ pass: true, code: "lines=2 bad=0" });
    expect(activityIntegersOnly("").pass).toBe(false);
    expect(activityIntegersOnly(`${good}\n{"ts":1796700000,"ev":1,"task":1,"act":3,"op":2,"res":0,"q":"buy"}`).pass).toBe(false);
    expect(activityIntegersOnly(`${good}\n{"ts":1796700000,"ev":"x","task":1,"act":3,"op":2,"res":0}`).pass).toBe(false);
  });
  it("finds event codes", () => {
    const t = good.replace('"ev":1', '"ev":8');
    expect(activityHasEvents(t, [8]).pass).toBe(true);
    expect(activityHasEvents(t, [9]).pass).toBe(false);
    expect(activityHasEvents(t, []).pass).toBe(false);
  });
  it("log_clean flags urls, key names and sentinels, and never returns the matched text", () => {
    const ok = ["exec outcome=1 op=2 res=47 ms=10 retries=0", "brain outcome=1 provider=1 ms=5 steps=1 http=200 reject=0 actions=[1]"];
    expect(logIsClean(ok, ["airpods"]).pass).toBe(true); // http=200 is a metric, not a URL
    for (const bad of ["see https://x.example/a", "key AIzaSyA1234567890abcdef", "x-goog-api-key set", "FAKE-KEY-for-debug", "said Buy AirPods now"]) {
      const r = logIsClean([...ok, bad], ["airpods"]);
      expect(r.pass, bad).toBe(false);
      expect(r.code).not.toMatch(/example|AIza|airpods/i);
    }
  });
  it("brain lines and exec res", () => {
    expect(noBrainLine(["fast_rule outcome=1 ms_from_stop=3"]).pass).toBe(true);
    expect(noBrainLine(["brain outcome=1 provider=1"]).pass).toBe(false);
    expect(execRes(["exec outcome=2 op=5 res=47 ms=800 retries=0"], 47).pass).toBe(true);
    expect(execRes(["exec outcome=2 op=5 res=471 ms=800 retries=0"], 47).pass).toBe(false);
  });
  it("sinceLine skips what ran before the row", () => {
    expect(logSince("a\nb\nc\n", 1)).toEqual(["b", "c"]);
    expect(verdict("no_brain_line", { log: "brain outcome=1\nfast_rule outcome=1\n" }, { sinceLine: 1 }).pass).toBe(true);
    expect(verdict("exec_res", { log: "exec outcome=1 op=1 res=24 ms=1 retries=0" }, { res: 24 }).pass).toBe(true);
    expect(verdict("exec_res", { log: "" }, {}).code).toBe("bad_params");
    expect(verdict("nope", {}).pass).toBe(false);
  });
  it("names today's file like safety/activity.rs", () => {
    expect(activityFileName(new Date(2026, 11, 8))).toBe("activity-2026-12-08.jsonl");
  });
});
