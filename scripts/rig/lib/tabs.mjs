// SPDX-License-Identifier: FSL-1.1-MIT
// Pure tab helpers for the F8 check. No Playwright import: unit tests (and CI, which does not install the rig
// packages) load this file directly.

/** Same tab count and the same URL in every position. */
export function sameTabs(before, after) {
  return before.length === after.length && before.every((u, i) => u === after[i]);
}

/** Number of www.youtube.com tabs among the URLs (unparsable URLs do not count). */
export function youtubeTabCount(urls) {
  return urls.filter((u) => {
    try { return new URL(u).hostname === "www.youtube.com"; } catch { return false; }
  }).length;
}
