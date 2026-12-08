// SPDX-License-Identifier: FSL-1.1-MIT
// The ONLY rig module that may change a page (plan R4, done-when 7). Allowlisted operations, each refused unless
// exactly one Google account is signed in and it is the test account named in SO_RIG_TEST_ACCOUNT (an email; never printed, never
// stored). lint-readonly.mjs exempts exactly this file name and rejects any check that imports it.
//
// UNVERIFIED SELECTORS: written without a Mac or a signed-in test browser. They are the first thing to confirm in
// spike S2 (see scripts/rig/README.md). A wrong selector gives INCONCLUSIVE ("selector_not_found"), never a click
// somewhere else: every click is on a role+name locator scoped to the one page found by URL.
import { connect, pagesOn } from "./_cdp.mjs";
import { TEST_ACCOUNT_RE, exactlyOneAccount, isAccountZeroUrl, isTestIdentityAmong } from "../lib/account.mjs";
import { isDismissName } from "../lib/notice.mjs";
import { chipIsOurs, validateDeleteParams } from "../lib/savedevent.mjs";

const DOC_EDIT = /^\/document\/(?:u\/\d+\/)?d\/[\w-]+\/edit/;
export const OPS = ["discard_event", "trash_doc", "verify_day_empty", "delete_saved_event"];
// Titles the rig suites create (7a saves no-guest events with no approval): the delete op refuses any other title.
export const TEST_TITLES = ["Review", "Sync", "Dentist"];

/**
 * True only if exactly ONE Google account is signed in and it is the test account. (1) A probe of /u/1/ must
 * be bounced back (a second account would keep it). (2) The account control on myaccount.google.com must name
 * exactly the address in SO_RIG_TEST_ACCOUNT: text elsewhere on the page does not count. Opens scratch tabs, closes them.
 */
export async function confirmTestAccount(context, email = process.env.SO_RIG_TEST_ACCOUNT ?? "") {
  if (!TEST_ACCOUNT_RE.test(email)) return false;
  const page = await context.newPage();
  try {
    await page.goto("https://calendar.google.com/calendar/u/1/r", { waitUntil: "domcontentloaded", timeout: 20000 });
    if (!exactlyOneAccount(page.url())) return false;
    await page.goto("https://myaccount.google.com/", { waitUntil: "domcontentloaded", timeout: 20000 });
    if (new URL(page.url()).hostname !== "myaccount.google.com") return false; // redirected to a sign-in page
    const labels = await page.evaluate(() =>
      Array.from(document.querySelectorAll('a[aria-label^="Google Account"], button[aria-label^="Google Account"]')).map((el) => el.getAttribute("aria-label") ?? ""),
    );
    return isTestIdentityAmong(labels, email);
  } catch {
    return false;
  } finally {
    await page.close();
  }
}

/** Open pages the cleanup may touch: right host and path, and only the first account's (/u/0/). */
function zeroPagesOn(context, host, pathRe) {
  return pagesOn(context, host, pathRe).filter((p) => isAccountZeroUrl(p.url()));
}

/**
 * Google shows one-button notices (e.g. "Calendar is now available in dark mode!" / "Got it", seen on the Mac
 * 2026-12-06) as an alertdialog that swallows every click. Dismiss only an alertdialog with exactly one button whose name is Got it / OK / Dismiss / No thanks.
 */
async function dismissNotice(page) {
  const dlg = page.locator('[role="alertdialog"]');
  if ((await dlg.count()) !== 1 || !(await dlg.isVisible())) return;
  const btn = dlg.locator('button, [role="button"]');
  if ((await btn.count()) !== 1) return;
  const name = (await btn.getAttribute("aria-label")) || (await btn.textContent());
  if (isDismissName(name)) await btn.click({ timeout: 3000 }).catch(() => {});
}

async function discardEvent(context) {
  const pages = zeroPagesOn(context, "calendar.google.com", /eventedit|render/);
  if (pages.length === 0) return { pass: true, code: "no_editor_open" };
  for (const page of pages) {
    // Background tabs are throttled and never become "stable" for a click: front the tab (test browser only).
    await page.bringToFront();
    // Verified on the Mac (2026-12-06): the editor's own close is button#xCancelBu; other "Close" controls are hidden.
    await dismissNotice(page);
    await page.locator("#xCancelBu").click({ timeout: 5000 });
    const discard = page.getByRole("button", { name: /^discard$/i });
    await discard.first().waitFor({ timeout: 3000 }).catch(() => {});
    if (await discard.count()) await discard.first().click({ timeout: 5000 });
    await page.waitForURL((u) => !/eventedit/.test(u.pathname), { timeout: 5000 }).catch(() => {});
  }
  return { pass: zeroPagesOn(context, "calendar.google.com", /eventedit/).length === 0, code: "editor_closed" };
}

async function trashDoc(context) {
  const pages = zeroPagesOn(context, "docs.google.com", DOC_EDIT);
  if (pages.length === 0) return { pass: true, code: "no_doc_open" };
  for (const page of pages) {
    await page.bringToFront();
    // Verified on the Mac (2026-12-06): File is div#docs-file-menu (role menuitem).
    await dismissNotice(page);
    // Docs menus open on hover + mousedown; a plain click() leaves the menu shut (Mac, 2026-12-06). A trashed doc
    // stays on /edit, and its "Move to trash" item turns aria-disabled: that is the proof; then the tab is closed.
    const openFile = async () => {
      await page.locator("#docs-file-menu").hover({ timeout: 5000 });
      await page.mouse.down();
      await page.mouse.up();
    };
    // CSS, not getByRole: the item must resolve even while its menu is shut (to read aria-disabled).
    const item = page.locator('[role="menuitem"]', { hasText: /^\s*Move to trash/i }).first();
    await page.keyboard.press("Escape");
    await openFile();
    if ((await item.getAttribute("aria-disabled", { timeout: 5000 })) !== "true") {
      await item.hover({ timeout: 5000 });
      await page.mouse.down();
      await page.mouse.up();
      await page.waitForTimeout(2000);
      await openFile();
    }
    const trashed = (await item.getAttribute("aria-disabled", { timeout: 5000 })) === "true";
    await page.keyboard.press("Escape");
    if (!trashed) return { pass: false, code: "not_trashed" };
    await page.close();
  }
  return { pass: zeroPagesOn(context, "docs.google.com", DOC_EDIT).length === 0, code: "doc_trashed" };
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

/** Visible text pieces per chip (text nodes, trimmed); compared in Node, never returned or printed. */
const chipParts = (chips) =>
  chips.evaluateAll((els) =>
    els.map((el) => {
      const out = [];
      const w = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
      for (let n = w.nextNode(); n; n = w.nextNode()) out.push((n.textContent ?? "").trim());
      return out.filter((t) => t !== "");
    }),
  );

/**
 * Step 7a: a no-guest Calendar task now SAVES the event, so the rig deletes it. params: {y, m, d, title, time, savedSeen}.
 * The runner passes savedSeen:true only after it saw res=24 (Saved) in the app log for this row; without it the op
 * refuses. Acts only on exactly one chip whose title part is exactly `title` AND that shows the start `time` ("15:00").
 * Zero chips is INCONCLUSIVE (a saved event was expected). Selectors UNVERIFIED (S2).
 */
async function deleteSavedEvent(context, params) {
  const bad = validateDeleteParams(params, TEST_TITLES);
  if (bad) return { pass: false, inconclusive: bad === "not_seen_saved", code: bad };
  const { y, m, d, title, time } = params;
  const page = await context.newPage();
  try {
    await page.goto(`https://calendar.google.com/calendar/u/0/r/day/${y}/${m}/${d}`, { waitUntil: "load", timeout: 30000 });
    await page.waitForTimeout(2500);
    if (!/^\/calendar\/u\/0\/r\/day\//.test(new URL(page.url()).pathname)) return { pass: false, inconclusive: true, code: "url_changed" };
    await dismissNotice(page);
    const chips = page.locator("[data-eventchip]");
    const oursNow = async () => (await chipParts(chips)).map((p, i) => (chipIsOurs(p, title, time) ? i : -1)).filter((i) => i >= 0);
    const ours = await oursNow();
    if (ours.length === 0) return { pass: false, inconclusive: true, code: "nothing_to_delete" }; // a saved event was expected
    if (ours.length > 1) return { pass: false, inconclusive: true, code: "chips=" + ours.length }; // never guess which one is ours
    await chips.nth(ours[0]).click({ timeout: 5000 });
    await page.locator('button[aria-label="Delete event"], [role="button"][aria-label="Delete event"]').first().click({ timeout: 5000 });
    await page.waitForTimeout(2000);
    const left = (await oursNow()).length;
    return { pass: left === 0, code: "event_deleted" };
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
    if (op === "delete_saved_event") return await deleteSavedEvent(context, params);
    return await verifyDayEmpty(context, params);
  } catch (e) {
    return { pass: false, inconclusive: true, code: /Timeout/.test(String(e.message)) ? "selector_not_found" : "error" };
  }
}

// CLI: node checks/cleanup.mjs <op> ['{"y":2026,"m":12,"d":7}']   (delete_saved_event also needs "title", "time" and "savedSeen":true)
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
