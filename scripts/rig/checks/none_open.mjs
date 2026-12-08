// SPDX-License-Identifier: FSL-1.1-MIT
// M4/F9: after a dropped review nothing was opened: no tab on the listed hosts. Output: a count only.
import { pagesOn } from "./_cdp.mjs";

export const id = "none_open";
const HOSTS = ["docs.google.com", "calendar.google.com", "www.youtube.com"];

/** params: {hosts?: string[] (subset of docs/calendar/youtube hosts; default docs.google.com)}. */
export async function runCheck({ context }, params = {}) {
  const hosts = Array.isArray(params.hosts) ? params.hosts.filter((h) => HOSTS.includes(h)) : ["docs.google.com"];
  const n = hosts.reduce((sum, h) => sum + pagesOn(context, h).length, 0);
  return { pass: hosts.length > 0 && n === 0, code: "tabs=" + n };
}
