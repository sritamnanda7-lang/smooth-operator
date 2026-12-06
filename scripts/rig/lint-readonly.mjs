#!/usr/bin/env node
// SPDX-License-Identifier: FSL-1.1-MIT
// Usage: node lint-readonly.mjs [checks dir]   (default: ./checks). Exit 1 if any check other than cleanup.mjs is
// not read-only (see lib/lint.mjs for the rules). Run it in CI and before every rig run.
import { readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { lintSource } from "./lib/lint.mjs";

const dir = process.argv[2] ?? join(dirname(fileURLToPath(import.meta.url)), "checks");
const files = readdirSync(dir).filter((f) => f.endsWith(".mjs")).sort();
if (files.length === 0) {
  console.error(`lint-readonly: no .mjs files in ${dir}`);
  process.exit(1);
}
let bad = 0;
for (const f of files) {
  for (const v of lintSource(readFileSync(join(dir, f), "utf8"), { file: f })) {
    console.error(`${f}:${v.line}: [${v.rule}] ${v.detail}`);
    bad++;
  }
}
console.log(`lint-readonly: ${files.length} files, ${bad} violation(s)`);
process.exit(bad ? 1 : 0);
