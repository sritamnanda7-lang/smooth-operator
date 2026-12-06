// SPDX-License-Identifier: FSL-1.1-MIT
// Run-report formatting (plan R7). Integers only; no page text, clipboard text or secrets can get in: rows are
// copied field by field through an allowlist and free text is length-capped and single-line.

export const RESULTS = ["PASS", "FAIL", "INCONCLUSIVE", "SKIP"];
export const ROW_KEYS = ["row", "id", "tag", "result", "ms", "runs", "passes", "check", "note"];
const MAX_NOTE = 120;

const isInt = (n) => Number.isInteger(n);

/** Throws on anything that would make the report unsafe or ambiguous. */
export function validateRun(run) {
  if (!run || typeof run !== "object") throw new Error("run is not an object");
  for (const k of ["date", "step", "os", "label", "rows"]) if (run[k] === undefined || run[k] === "") throw new Error(`run.${k} is required`);
  if (!/^\d{4}-\d{2}-\d{2}$/.test(run.date)) throw new Error("run.date must be YYYY-MM-DD");
  if (!isInt(run.step)) throw new Error("run.step must be an integer");
  if (!/^macOS \d+(\.\d+){0,2}( \w+)?$/.test(run.os)) throw new Error('run.os must look like "macOS 26.5.1 arm64"');
  if (!Array.isArray(run.rows)) throw new Error("run.rows must be an array");
  for (const r of run.rows) {
    for (const k of Object.keys(r)) if (!ROW_KEYS.includes(k)) throw new Error(`row ${r.row ?? "?"}: field "${k}" is not allowed in a report`);
    if (typeof r.row !== "string" || !r.row) throw new Error("row id missing");
    if (!RESULTS.includes(r.result)) throw new Error(`row ${r.row}: result must be one of ${RESULTS.join("/")}`);
    for (const k of ["ms", "runs", "passes"]) if (r[k] !== undefined && !(isInt(r[k]) && r[k] >= 0)) throw new Error(`row ${r.row}: ${k} must be a non-negative integer`);
    if (r.note !== undefined && (typeof r.note !== "string" || r.note.length > MAX_NOTE || /[\r\n]/.test(r.note))) throw new Error(`row ${r.row}: note must be one line of at most ${MAX_NOTE} characters`);
  }
}

const cell = (v) => (v === undefined ? "" : String(v).replace(/\|/g, "/"));

/** @returns {string} markdown */
export function formatReport(run) {
  validateRun(run);
  const count = (res) => run.rows.filter((r) => r.result === res).length;
  const lines = [
    `# Rig run ${run.date}, step ${run.step}`,
    "",
    `- OS: ${run.os}`,
    `- Label: ${run.label}`,
    `- Rows: ${run.rows.length} (PASS ${count("PASS")}, FAIL ${count("FAIL")}, INCONCLUSIVE ${count("INCONCLUSIVE")}, SKIP ${count("SKIP")})`,
    "",
    "| Row | Id | Tag | Result | Runs | Passes | ms | Check | Note |",
    "|---|---|---|---|---|---|---|---|---|",
  ];
  for (const r of run.rows) {
    lines.push(`| ${cell(r.row)} | ${cell(r.id)} | ${cell(r.tag)} | ${r.result} | ${cell(r.runs)} | ${cell(r.passes)} | ${cell(r.ms)} | ${cell(r.check)} | ${cell(r.note)} |`);
  }
  lines.push("");
  return lines.join("\n");
}

/** Done-when 1: two runs have the same verdict per row. @returns {{same: boolean, diffs: string[]}} */
export function compareRuns(a, b) {
  const diffs = [];
  const bm = new Map(b.rows.map((r) => [r.row, r.result]));
  const am = new Map(a.rows.map((r) => [r.row, r.result]));
  for (const [row, res] of am) {
    if (!bm.has(row)) diffs.push(`${row}: missing in second run`);
    else if (bm.get(row) !== res) diffs.push(`${row}: ${res} then ${bm.get(row)}`);
  }
  for (const row of bm.keys()) if (!am.has(row)) diffs.push(`${row}: missing in first run`);
  return { same: diffs.length === 0, diffs };
}

/** WER-style summary line for speech runs: integers only (per mille). */
export function permille(num, den) {
  if (!isInt(num) || !isInt(den) || den <= 0 || num < 0) throw new Error("permille needs integers, den > 0");
  return Math.round((num * 1000) / den);
}
