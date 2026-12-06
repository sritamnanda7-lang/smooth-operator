// SPDX-License-Identifier: FSL-1.1-MIT
// Pure helpers for checks/cleanup.mjs (plan R4): who is signed in, and which pages the cleanup may act on.
// No browser and no Playwright here, so they are unit-tested without a Mac. Emails are compared, never printed.

const EMAIL_G = /[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}/g;
export const TEST_ACCOUNT_RE = /^[^@\s]+@[^@\s]+\.[^@\s]+$/;

/** Every email address inside the text of the signed-in account control (e.g. its aria-label), lowercased. */
export function emailsIn(label) {
  return [...String(label ?? "").matchAll(EMAIL_G)].map((m) => m[0].toLowerCase());
}

/**
 * True only if the signed-in identity IS the test account: the account control names exactly one address and it is
 * the configured one, character for character (case aside). A page that merely mentions the address does not count.
 */
export function isTestIdentity(label, testAccount) {
  if (!TEST_ACCOUNT_RE.test(String(testAccount ?? ""))) return false;
  const found = emailsIn(label);
  return found.length === 1 && found[0] === testAccount.toLowerCase();
}

/**
 * myaccount.google.com has several "Google Account…" controls; only one (the account switcher) names an address
 * (verified on the Mac, 2026-12-06). True only if exactly one label names an address and it is the test account.
 */
export function isTestIdentityAmong(labels, testAccount) {
  const named = (labels ?? []).filter((l) => emailsIn(l).length > 0);
  return named.length === 1 && isTestIdentity(named[0], testAccount);
}

/**
 * Where a probe of `/u/1/` landed. Google keeps /u/1/ only when a second account is signed in; with exactly one it
 * redirects to /u/0/. True = exactly one account (the probe lost its /u/1/).
 */
export function exactlyOneAccount(urlAfterProbe) {
  try {
    const u = new URL(urlAfterProbe);
    if (!/(^|\.)google\.com$/.test(u.hostname)) return false; // sign-in page, consent page, anything else
    return !/\/u\/[1-9]\d*(\/|$)/.test(u.pathname) && u.searchParams.get("authuser") === null;
  } catch {
    return false;
  }
}

/**
 * The cleanup acts only on the first account's pages: a path with /u/0/, or one with no /u/N/ segment at all and no
 * authuser other than 0. Any /u/1/, /u/2/ ... or authuser=1 is refused.
 */
export function isAccountZeroUrl(url) {
  try {
    const u = new URL(url);
    if (u.protocol !== "https:") return false;
    if (/\/u\/\d+(\/|$)/.test(u.pathname)) return /\/u\/0(\/|$)/.test(u.pathname);
    const au = u.searchParams.get("authuser");
    return au === null || au === "0";
  } catch {
    return false;
  }
}
