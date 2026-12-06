// SPDX-License-Identifier: FSL-1.1-MIT
// Rig R5: Mac state snapshots (pure diff in lib/macstate.mjs) and the static promises of macstate.js.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { diffState, validateSnapshot } from "../../../scripts/rig/lib/macstate.mjs";

const RIG = join(import.meta.dirname, "..", "..", "..", "scripts", "rig");
const H = "a".repeat(43) + "=";
const snap = (o: object = {}): any => ({ front: "com.apple.finder", cursor: { x: 100, y: 200 }, clip: { count: 7, sha256: H }, ts: 1, ...o });

describe("validateSnapshot", () => {
  it("accepts a normal snapshot and a null digest (empty clipboard)", () => {
    expect(() => validateSnapshot(snap())).not.toThrow();
    expect(() => validateSnapshot(snap({ clip: { count: 0, sha256: null } }))).not.toThrow();
  });
  it("rejects non-integer cursor, bad digest, bad bundle id and extra fields (no text can ride along)", () => {
    expect(() => validateSnapshot(snap({ cursor: { x: 1.5, y: 2 } }))).toThrow(/cursor/);
    expect(() => validateSnapshot(snap({ clip: { count: 1, sha256: "hello world" } }))).toThrow(/sha256/);
    expect(() => validateSnapshot(snap({ front: "Some App!" }))).toThrow(/front/);
    expect(() => validateSnapshot(snap({ text: "secret" }))).toThrow(/unexpected/);
    expect(() => validateSnapshot(snap({ clip: { count: -1, sha256: null } }))).toThrow(/count/);
  });
});

describe("diffState", () => {
  it("nothing changed", () => {
    expect(diffState(snap(), snap())).toEqual({ frontChanged: false, frontAllowed: true, cursorMoved: false, clipChanged: false, clipRestored: true });
  });
  it("detects a cursor move of one pixel and respects a tolerance", () => {
    const moved = snap({ cursor: { x: 101, y: 200 } });
    expect(diffState(snap(), moved).cursorMoved).toBe(true);
    expect(diffState(snap(), moved, { cursorTolerance: 1 }).cursorMoved).toBe(false);
  });
  it("front app change is allowed only for listed bundle ids", () => {
    const to = snap({ front: "com.google.chrome.for.testing" });
    expect(diffState(snap(), to)).toMatchObject({ frontChanged: true, frontAllowed: false });
    expect(diffState(snap(), to, { allowFront: ["com.google.chrome.for.testing"] })).toMatchObject({ frontChanged: true, frontAllowed: true });
  });
  it("clipboard: count may change while the content is restored", () => {
    expect(diffState(snap(), snap({ clip: { count: 9, sha256: H } }))).toMatchObject({ clipChanged: true, clipRestored: true });
    expect(diffState(snap(), snap({ clip: { count: 8, sha256: "b".repeat(43) + "=" } }))).toMatchObject({ clipChanged: true, clipRestored: false });
  });
});

describe("macstate.js (static promises)", () => {
  const src = readFileSync(join(RIG, "macstate.js"), "utf8");
  const code = src.split("\n").filter((l) => !l.trim().startsWith("//")).join("\n");
  it("uses the ObjC bridge only: no System Events, no UI scripting, no shell", () => {
    for (const bad of ["System Events", "Application(", "doShellScript", "currentApplication", "sendEvent", "CGEvent"]) expect(code.includes(bad), bad).toBe(false);
    expect(code).toContain('ObjC.import("AppKit")');
  });
  it("never reads clipboard text into a string", () => {
    for (const bad of ["stringForType", "propertyListForType", "readObjectsForClasses", "pasteboardItems", "stringValue", "NSString.alloc", "initWithData"]) expect(code.includes(bad), bad).toBe(false);
    expect(code).toContain("dataForType");
    expect(code).toContain("CCHmac");
    expect(code).toContain("kCCHmacAlgSHA256");
    expect(code).not.toContain("CC_SHA256");
    // macOS 26 has no bridge support for CommonCrypto: bind CCHmac (libSystem) instead of importing the framework.
    expect(code).toContain('ObjC.bindFunction("CCHmac"');
    expect(code).not.toContain('ObjC.import("CommonCrypto")');
    expect(code).toMatch(/const kCCHmacAlgSHA256 = 2;/);
  });
  it("keys the digest with a per-run salt passed as an argument, and refuses to run without one", () => {
    expect(code).toMatch(/function run\(argv\)/);
    expect(code).toMatch(/argv\[0\]/);
    expect(code).toMatch(/salt\.length < 16/);
    expect(code).toMatch(/throw new Error/);
    // The salt is never printed and never written down by the script.
    const out = code.split("JSON.stringify(")[1] ?? "";
    expect(out).not.toContain("salt");
    expect(src).toMatch(/osascript -l JavaScript scripts\/rig\/macstate\.js <salt>/);
  });
  it("prints only front, cursor, clip count/digest and a timestamp", () => {
    const out = code.split("JSON.stringify(")[1] ?? "";
    for (const k of ["front:", "cursor:", "clip:", "ts:"]) expect(out).toContain(k);
    expect(code).not.toMatch(/console\.log|\$\.puts|writeToFile|NSFileManager/);
  });
  it("records frontmost bundle id, mouse location and change count", () => {
    for (const s of ["frontmostApplication", "bundleIdentifier", "mouseLocation", "changeCount"]) expect(code).toContain(s);
  });
});
