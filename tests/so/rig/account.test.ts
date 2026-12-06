// SPDX-License-Identifier: FSL-1.1-MIT
// Rig R4 cleanup guard (review fix round 1): exactly one signed-in account, exactly the test account, /u/0/ pages only.
// Pure helpers in scripts/rig/lib/account.mjs; the static promises of checks/cleanup.mjs are read from its source.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { emailsIn, exactlyOneAccount, isAccountZeroUrl, isTestIdentity, isTestIdentityAmong } from "../../../scripts/rig/lib/account.mjs";

const RIG = join(import.meta.dirname, "..", "..", "..", "scripts", "rig");
const ME = "so.rig.tester@gmail.com";

describe("isTestIdentity: the account control must name exactly the test address", () => {
  it("accepts the exact address, any case, inside the usual label", () => {
    expect(isTestIdentity(`Google Account: Rig Tester  \n(${ME})`, ME)).toBe(true);
    expect(isTestIdentity(`Google Account: X (${ME.toUpperCase()})`, ME)).toBe(true);
  });
  it("rejects a different address, a longer one containing it, and a prefix of it", () => {
    expect(isTestIdentity("Google Account: X (other@gmail.com)", ME)).toBe(false);
    expect(isTestIdentity(`Google Account: X (x${ME})`, ME)).toBe(false);
    expect(isTestIdentity(`Google Account: X (${ME}.evil.com)`, ME)).toBe(false);
    expect(isTestIdentity("Google Account: X (so.rig.tester@gmail.co)", ME)).toBe(false);
  });
  it("rejects a label with two addresses, no address, or nothing", () => {
    expect(isTestIdentity(`${ME} and other@gmail.com`, ME)).toBe(false);
    expect(isTestIdentity("Google Account: X", ME)).toBe(false);
    expect(isTestIdentity("", ME)).toBe(false);
    expect(isTestIdentity(null, ME)).toBe(false);
  });
  it("rejects when the configured account is not an email", () => {
    for (const bad of ["", undefined, "not-an-email", "a b@c.d"]) expect(isTestIdentity(`X (${ME})`, bad as any)).toBe(false);
  });
  it("emailsIn lists lowercased addresses only", () => {
    expect(emailsIn("A@B.com, c.d+e@f.org")).toEqual(["a@b.com", "c.d+e@f.org"]);
  });
});

describe("exactlyOneAccount: the /u/1/ probe must be bounced back", () => {
  it("one account: the probe lands on /u/0/", () => {
    expect(exactlyOneAccount("https://calendar.google.com/calendar/u/0/r")).toBe(true);
    expect(exactlyOneAccount("https://calendar.google.com/calendar/r")).toBe(true);
  });
  it("two accounts: the probe keeps /u/1/ (or /u/2/, or authuser)", () => {
    expect(exactlyOneAccount("https://calendar.google.com/calendar/u/1/r")).toBe(false);
    expect(exactlyOneAccount("https://calendar.google.com/calendar/u/2/r")).toBe(false);
    expect(exactlyOneAccount("https://calendar.google.com/calendar/r?authuser=1")).toBe(false);
  });
  it("a sign-in page, another host and garbage are not 'one account'", () => {
    expect(exactlyOneAccount("https://accounts.evil.com/ServiceLogin")).toBe(false);
    expect(exactlyOneAccount("https://google.com.evil.com/calendar/u/0/r")).toBe(false);
    expect(exactlyOneAccount("not a url")).toBe(false);
  });
});

describe("isAccountZeroUrl: act only on the first account's pages", () => {
  it("accepts /u/0/ and pages with no account segment", () => {
    for (const u of ["https://calendar.google.com/calendar/u/0/r/eventedit", "https://docs.google.com/document/u/0/d/abc/edit", "https://docs.google.com/document/d/abc/edit", "https://docs.google.com/document/d/abc/edit?authuser=0"]) expect(isAccountZeroUrl(u), u).toBe(true);
  });
  it("refuses /u/1/, /u/10/, authuser=1 and non-https", () => {
    for (const u of ["https://calendar.google.com/calendar/u/1/r/eventedit", "https://docs.google.com/document/u/10/d/abc/edit", "https://docs.google.com/document/d/abc/edit?authuser=1", "http://docs.google.com/document/d/abc/edit", "nope"]) expect(isAccountZeroUrl(u), u).toBe(false);
  });
});

describe("cleanup.mjs uses them (static)", () => {
  const src = readFileSync(join(RIG, "checks", "cleanup.mjs"), "utf8");
  it("confirmTestAccount probes /u/1/ and reads the account control, not the page text", () => {
    expect(src).toContain("/calendar/u/1/");
    expect(src).toContain("exactlyOneAccount(");
    expect(src).toContain("isTestIdentityAmong(");
    expect(src).not.toMatch(/innerText|includes\(e\.toLowerCase/);
  });
  it("every page it may change is filtered to /u/0/ and none is found by pagesOn alone", () => {
    expect(src).toContain("isAccountZeroUrl(");
    const body = src.split("export async function runOp")[0];
    const uses = body.split("\n").filter((l) => /pagesOn\(/.test(l) && !l.includes("function zeroPagesOn") && !l.includes("import"));
    for (const l of uses) expect(l, l).toMatch(/^\s*return pagesOn\(context, host, pathRe\)\.filter\(/);
  });
  it("the test account address is never logged or returned", () => {
    expect(src).not.toMatch(/console\.(log|error)\([^)]*(email|SO_RIG_TEST_ACCOUNT)/);
  });
});

describe("isTestIdentityAmong: several account controls, exactly one names an address (Mac census 2026-12-06)", () => {
  it("passes when the only labelled control is the test account", () => {
    expect(isTestIdentityAmong(["Google Account", "Google Account settings", `Google Account: Rig Tester (${ME})`], ME)).toBe(true);
  });
  it("fails with no address, two addresses, or another account", () => {
    expect(isTestIdentityAmong(["Google Account", "Google Account settings"], ME)).toBe(false);
    expect(isTestIdentityAmong([`Google Account: A (${ME})`, "Google Account: B (other@example.com)"], ME)).toBe(false);
    expect(isTestIdentityAmong(["Google Account: B (other@example.com)"], ME)).toBe(false);
    expect(isTestIdentityAmong([], ME)).toBe(false);
  });
});
