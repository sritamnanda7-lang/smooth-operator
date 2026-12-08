#!/usr/bin/env node
// SPDX-License-Identifier: FSL-1.1-MIT
// Usage: node log-check.mjs <id> ['{"sinceLine":N,...}']  -> one JSON line {id, pass, code}; exit 0 pass, 1 fail,
// 3 inconclusive (file unreadable, log rotated since the mark, sinceLine past the end, no data). Read-only: reads the app log and today's activity file, prints counts only.
//   activity_integers            M5: every activity line is numbers only (and the file has lines)
//   activity_has {evs:[8]}       F9/M4: those event codes are in the file (8 = Stopped)
//   (log checks also take the mark from `run.sh logmark`: {sinceLine, ino, size})
//   log_clean {sinceLine, sentinels:[...]}   M6: no URL, key name or sentinel in the log
//   no_brain_line {sinceLine}    M3/V4: the brain was never called
//   exec_res {sinceLine, res}    M2/M4/F5: an exec line with this res code (47 Stopped, 71 Awaiting, 24 Saved)
import { readFileSync, statSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { LOG_CHECK_IDS, activityFileName, verdict } from "./lib/logcheck.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const debugId = () => JSON.parse(readFileSync(join(here, "..", "..", "desktop", "src-tauri", "tauri.debug.json"), "utf8")).identifier;
const logPath = () => process.env.SO_RIG_LOG ?? join(homedir(), "Library", "Logs", debugId(), "smooth-operator.log");
const activityPath = () => process.env.SO_RIG_ACTIVITY_FILE ?? join(homedir(), "Library", "Application Support", debugId(), "activity", activityFileName());


if (import.meta.url === `file://${process.argv[1]}`) {
  const [id, raw] = process.argv.slice(2);
  let out;
  try {
    if (!LOG_CHECK_IDS.includes(id ?? "")) throw new Error("usage");
    const needsActivity = id === "activity_integers" || id === "activity_has";
    const file = needsActivity ? activityPath() : logPath();
    const st = statSync(file);
    if (st.size === 0 && !needsActivity) throw new Error("empty");
    const text = readFileSync(file, "utf8");
    out = verdict(id, needsActivity ? { activity: text } : { log: text, ino: statSync(file).ino, size: st.size }, raw ? JSON.parse(raw) : {});
  } catch (e) {
    out = { pass: false, inconclusive: true, code: "unreadable" };
  }
  console.log(JSON.stringify({ id, pass: !!out.pass, code: out.code }));
  process.exit(out.pass ? 0 : out.inconclusive ? 3 : 1);
}
