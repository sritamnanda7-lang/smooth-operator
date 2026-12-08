#!/usr/bin/env node
// SPDX-License-Identifier: FSL-1.1-MIT
// Usage: node suite-check.mjs <name>   e.g. step7a -> loads suites/<name>.json, validates it, lists rows by tag and
// the check files it needs. Exit 1 on any problem. Lets a run pick its suite by name (no path to type).
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { LOG_CHECKS, requiredCheckFiles, validateSuite } from "./lib/suite.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const name = process.argv[2] ?? "";
if (!/^step\d+[a-z]?$/.test(name)) {
  console.error("usage: suite-check.mjs <step6|step7a|...>");
  process.exit(2);
}
const file = join(here, "suites", `${name}.json`);
if (!existsSync(file)) {
  console.error(`suite-check: no suite ${name}`);
  process.exit(1);
}
const suite = JSON.parse(readFileSync(file, "utf8"));
const problems = validateSuite(suite);
for (const id of requiredCheckFiles(suite)) if (!existsSync(join(here, "checks", `${id}.mjs`))) problems.push(`missing checks/${id}.mjs`);
if (suite.rows.some((r) => (r.checks ?? []).some((c) => LOG_CHECKS.includes(c))) && !existsSync(join(here, "log-check.mjs"))) problems.push("missing log-check.mjs");
if (problems.length) {
  console.error(problems.join("\n"));
  process.exit(1);
}
for (const tag of ["AUTO", "SPOT", "GATE"]) console.log(`${tag}: ${suite.rows.filter((r) => r.tag === tag).map((r) => r.row).join(" ")}`);
console.log(`suite ${name} ok`);
