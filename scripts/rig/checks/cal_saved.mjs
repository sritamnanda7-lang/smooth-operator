// SPDX-License-Identifier: FSL-1.1-MIT
// F5/F7/V2 (step 7a): a no-guest event is SAVED, so the editor is gone. The log's `res=24` (Saved) is the proof of
// Save; this only checks the page agrees: a Calendar tab is open and none is on the editor. Chip text is compared,
// never returned; a title that is not visible in the current view is not a failure (the view may be another week).
import { pagesOn } from "./_cdp.mjs";

export const id = "cal_saved";

const chipTexts = () => {
  return Array.from(document.querySelectorAll("[data-eventchip]")).map((c) => c.textContent ?? "");
};

/** params: {title?: string}. Code: editors=N chip=1|0|na. */
export async function runCheck({ context }, params = {}) {
  const editors = pagesOn(context, "calendar.google.com", /eventedit|\/render/).length;
  const cals = pagesOn(context, "calendar.google.com");
  if (cals.length === 0) return { pass: false, code: "no_calendar_tab" };
  let chip = "na";
  if (typeof params.title === "string") {
    const texts = await cals[0].evaluate(chipTexts);
    chip = texts.length === 0 ? "na" : texts.some((t) => t.includes(params.title)) ? "1" : "0";
  }
  return { pass: editors === 0, code: `editors=${editors} chip=${chip}` };
}
