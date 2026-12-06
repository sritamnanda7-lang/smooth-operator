// SPDX-License-Identifier: FSL-1.1-MIT
// F8: after the app is quit mid-task, nothing further happens in the test browser: no new tab, no closed tab and no
// URL change for quietMs. (A reused tab may legitimately be left on /results, so no /watch tab is required.)
import { sleep } from "./_cdp.mjs";

export const id = "no_navigation";

/** Pure: same tab count and the same URL in every position. */
export function sameTabs(before, after) {
  return before.length === after.length && before.every((u, i) => u === after[i]);
}

/** params: {quietMs?: integer 1000..30000 (default 5000)}. Output: tab count and change flag only, never URLs. */
export async function runCheck({ context }, params = {}) {
  const q = params.quietMs;
  const quietMs = Number.isInteger(q) && q >= 1000 && q <= 30000 ? q : 5000;
  const urls = () => context.pages().map((p) => p.url());
  const before = urls();
  await sleep(quietMs);
  const after = urls();
  return { pass: sameTabs(before, after), code: `tabs=${before.length}->${after.length} changed=${sameTabs(before, after) ? 0 : 1}` };
}
