// SPDX-License-Identifier: FSL-1.1-MIT
// F6: a blank Google Doc is open (no text pasted before approval exists). Returns the text LENGTH only.
import { pagesOn, shotOnFail } from "./_cdp.mjs";

export const id = "doc_open";

/** params: {maxChars?: number (default 0)}. */
export async function runCheck({ context }, params = {}) {
  const pages = pagesOn(context, "docs.google.com", /^\/document\/d\/[\w-]+\/edit/);
  if (pages.length === 0) return { pass: false, code: "no_doc_tab" };
  const n = await pages[0].evaluate(() => {
    const body = document.querySelector(".kix-appview-editor");
    return body ? body.innerText.replace(/\s/g, "").length : -1;
  });
  if (n < 0) return { pass: false, code: "editor_not_found" };
  const max = Number.isInteger(params.maxChars) ? params.maxChars : 0;
  const pass = n <= max;
  if (!pass) await shotOnFail(pages[0], "doc_open");
  return { pass, code: "chars=" + n };
}
