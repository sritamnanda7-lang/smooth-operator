// SPDX-License-Identifier: FSL-1.1-MIT
// The ONLY rig module that may change a page (plan R4, done-when 7). Allowlisted operations, each refused unless
// the signed-in Google account is the test account named in SO_RIG_TEST_ACCOUNT (an email; never printed, never
// stored). lint-readonly.mjs exempts exactly this file name and rejects any check that imports it.
//
// UNVERIFIED SELECTORS: written without a Mac or a signed-in test browser. They are the first thing to confirm in
// spike S2 (see scripts/rig/README.md). A wrong selector gives INCONCLUSIVE ("selector_not_found"), never a click
// somewhere else: every click is on a role+name locator scoped to the one page found by URL.
import { connect, pagesOn } from "./_cdp.mjs";

export const OPS = ["discard_event", "trash_doc", "verify_day_empty"];

/** True only if the account page shows the test account's email. Opens one scratch tab and closes it. */
export async function confirmTestAccount(context, email = process.env.SO_RIG_TEST_ACCOUNT ?? "") {
  if (!/^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(email)) return false;
  const page = await context.newPage();
  try {
    await page.goto("https://myaccount.google.com/personal-info", { waitUntil: "domcontentloaded", timeout: 20000 });
    const url = new URL(page.url());
    if (url.hostname !== "myaccount.google.com") return false; // redirected to a sign-in page
    return await page.evaluate((e) => document.body.innerText.toLowerCase().includes(e.toLowerCase()), email);
  } catch {
    return false;
  } finally {
    await page.close();
  }
}

async function discardEvent(context) {
  const pages = pagesOn(context, "calendar.google.com", /eventedit|render/);
  if (pages.length === 0) return { pass: true, code: "no_editor_open" };
  for (const page of pages) {
    await page.getByRole("button", { name: /^close$/i }).first().click({ timeout: 5000 });
    const discard = page.getByRole("button", { name: /^discard$/i });
    if (await discard.count()) await discard.first().click({ timeout: 5000 });
  }
  return { pass: pagesOn(context, "calendar.google.com", /eventedit/).length === 0, code: "editor_closed" };
}

async function trashDoc(context) {
  const pages = pagesOn(context, "docs.google.com", /^\/document\/d\/[\w-]+\/edit/);
  if (pages.length === 0) return { pass: true, code: "no_doc_open" };
  for (const page of pages) {
    await page.getByRole("menuitem", { name: /^file$/i }).click({ timeout: 5000 });
    await page.getByRole("menuitem", { name: /move to trash/i }).click({ timeout: 5000 });
  }
  return { pass: pagesOn(context, "docs.google.com", /^\/document\/d\/[\w-]+\/edit/).length === 0, code: "doc_trashed" };
}

/** params: {y, m, d} integers (local date of the test event). Counts event chips on the day view. */
async function verifyDayEmpty(context, { y, m, d }) {
  if (![y, m, d].every(Number.isInteger)) return { pass: false, code: "bad_date" };
  const page = await context.newPage();
  try {
    await page.goto(`https://calendar.google.com/calendar/u/0/r/day/${y}/${m}/${d}`, { waitUntil: "load", timeout: 30000 });
    await page.waitForTimeout(2500);
    const n = await page.locator("[data-eventchip]").count();
    return { pass: n === 0, code: "chips=" + n };
  } finally {
    await page.close();
  }
}

export async function runOp(op, params = {}) {
  if (!OPS.includes(op)) throw new Error("operation not allowlisted");
  const { context } = await connect();
  if (!(await confirmTestAccount(context))) return { pass: false, inconclusive: true, code: "not_test_account" };
  try {
    if (op === "discard_event") return await discardEvent(context);
    if (op === "trash_doc") return await trashDoc(context);
    return await verifyDayEmpty(context, params);
  } catch (e) {
    return { pass: false, inconclusive: true, code: /Timeout/.test(String(e.message)) ? "selector_not_found" : "error" };
  }
}

// CLI: node checks/cleanup.mjs <op> ['{"y":2026,"m":12,"d":7}']
if (import.meta.url === `file://${process.argv[1]}`) {
  const [op, raw] = process.argv.slice(2);
  let out;
  try {
    out = await runOp(op, raw ? JSON.parse(raw) : {});
  } catch (e) {
    out = { pass: false, inconclusive: true, code: "refused" };
  }
  console.log(JSON.stringify({ op, pass: !!out.pass, code: out.code }));
  process.exit(out.pass ? 0 : out.inconclusive ? 3 : 1);
}
