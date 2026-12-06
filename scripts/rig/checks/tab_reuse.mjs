// SPDX-License-Identifier: FSL-1.1-MIT
// F4: the second YouTube task reused the first tab (one YouTube watch tab, not two).
import { pagesOn } from "./_cdp.mjs";

export const id = "tab_reuse";

/** params: {maxTabs?: number (default 1)}. */
export async function runCheck({ context }, params = {}) {
  const max = Number.isInteger(params.maxTabs) ? params.maxTabs : 1;
  const n = pagesOn(context, "www.youtube.com", /^\/watch/).length;
  return { pass: n >= 1 && n <= max, code: "watch_tabs=" + n };
}
