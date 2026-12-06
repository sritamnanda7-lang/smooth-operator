#!/usr/bin/env node
// SPDX-License-Identifier: FSL-1.1-MIT
// Usage: node report.mjs <run.json> <out.md>          write a markdown report (e.g. draft/loop-runs/<date>-rig.md)
//        node report.mjs --compare <a.json> <b.json>  exit 1 if the two runs differ in any row verdict
import { readFileSync, writeFileSync } from "node:fs";
import { compareRuns, formatReport } from "./lib/report.mjs";

const [a, b, c] = process.argv.slice(2);
try {
  if (a === "--compare") {
    const r = compareRuns(JSON.parse(readFileSync(b, "utf8")), JSON.parse(readFileSync(c, "utf8")));
    console.log(r.same ? "same verdicts" : `different verdicts:\n${r.diffs.join("\n")}`);
    process.exit(r.same ? 0 : 1);
  }
  if (!a || !b || !b.endsWith(".md") || b.includes("/shots/")) {
    console.error("usage: report.mjs <run.json> <out.md> | --compare <a.json> <b.json>");
    process.exit(2);
  }
  writeFileSync(b, formatReport(JSON.parse(readFileSync(a, "utf8"))));
  console.log(`wrote ${b}`);
} catch (e) {
  console.error(`report: ${e.message}`);
  process.exit(1);
}
