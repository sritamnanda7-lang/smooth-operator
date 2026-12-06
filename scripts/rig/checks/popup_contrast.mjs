// SPDX-License-Identifier: FSL-1.1-MIT
// F9: the popup's code field is readable. Needs the popup page ALREADY open (the rig may not open pages).
import { contrastRatio, isReadable } from "../lib/contrast.mjs";
import { shotOnFail } from "./_cdp.mjs";

export const id = "popup_contrast";

export async function runCheck({ context }) {
  const page = context.pages().find((p) => /^chrome-extension:\/\/[a-p]{32}\/popup\.html/.test(p.url()));
  if (!page) return { pass: false, inconclusive: true, code: "popup_not_open" };
  const c = await page.evaluate(() => {
    const el = document.querySelector("#digits");
    if (!el) return null;
    const s = getComputedStyle(el);
    return { fg: s.color, bg: s.backgroundColor, page: getComputedStyle(document.body).backgroundColor };
  });
  if (!c) return { pass: false, inconclusive: true, code: "digits_field_hidden" };
  // A transparent field shows the page behind it.
  const bg = /rgba\(\d+, \d+, \d+, 0\)/.test(c.bg) ? c.page : c.bg;
  const ratio = contrastRatio(c.fg, bg);
  const pass = isReadable(c.fg, bg);
  if (!pass) await shotOnFail(page, "popup_contrast");
  return { pass, code: ratio === null ? "color_unparsed" : "ratio_x10=" + Math.round(ratio * 10) };
}
