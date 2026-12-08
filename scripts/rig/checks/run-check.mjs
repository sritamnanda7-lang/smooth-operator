// SPDX-License-Identifier: FSL-1.1-MIT
// Usage: node checks/run-check.mjs <check id> ['{"param":1}']   -> one JSON line {id, pass, code, ms}; exit 0 = pass,
// 1 = fail, 3 = inconclusive. Read-only: see lint-readonly.mjs.
import { connect, sleep } from "./_cdp.mjs";

const IDS = ["yt_playing", "tab_reuse", "cal_fields", "doc_open", "popup_contrast", "no_navigation", "cal_saved", "none_open"];
const [id, raw] = process.argv.slice(2);
if (!IDS.includes(id ?? "")) {
  console.error("usage: run-check.mjs <" + IDS.join("|") + "> [json params]");
  process.exit(2);
}
const t0 = Date.now();
let out;
try {
  const mod = await import("./" + id + ".mjs");
  const ctx = await connect();
  out = await mod.runCheck(ctx, raw ? JSON.parse(raw) : {});
} catch (e) {
  out = { pass: false, inconclusive: true, code: "error:" + String(e.message).slice(0, 60).replace(/[\r\n]/g, " ") };
}
await sleep(0);
console.log(JSON.stringify({ id, pass: !!out.pass, code: out.code, ms: Date.now() - t0 }));
process.exit(out.pass ? 0 : out.inconclusive ? 3 : 1);
