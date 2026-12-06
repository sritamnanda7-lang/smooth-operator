// SPDX-License-Identifier: FSL-1.1-MIT
// SO Debug is opened by LaunchServices (cwd "/", read-only), where the debug-only cwd-relative bindings export
// panics. The fix lives in the rig, not in Handy core: build-debug.sh makes the bundle's main executable a compiled
// stub that chdir()s to a writable rig folder and execv()s the real binary.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

const ROOT = join(import.meta.dirname, "..", "..", "..");
const sh = readFileSync(join(ROOT, "scripts", "rig", "build-debug.sh"), "utf8");
const lib = readFileSync(join(ROOT, "desktop", "src-tauri", "src", "lib.rs"), "utf8");

describe("SO Debug launcher (build-debug.sh)", () => {
  it("moves the real binary aside and compiles a stub as the main executable", () => {
    expect(sh).toContain('mv "$APP/Contents/MacOS/$EXE" "$APP/Contents/MacOS/$EXE-bin"');
    expect(sh).toMatch(/clang [^\n]*-o "\$APP\/Contents\/MacOS\/\$EXE" - <<'STUB'/);
  });
  it("chdir()s to a writable rig folder, then execv()s (never spawns) the real binary", () => {
    expect(sh).toContain(`snprintf(run, sizeof run, "%s/run", rig) >= (int)sizeof run`);
    expect(sh).toContain("chdir(run)");
    expect(sh).toContain("execv(real, argv)");
    expect(sh).not.toMatch(/posix_spawn|fork\(|system\(/);
    expect(sh.indexOf("chdir(run)")).toBeLessThan(sh.indexOf("execv(real, argv)"));
  });
  it("refuses on path truncation and tightens existing rig folders to 0700", () => {
    expect(sh).toMatch(/snprintf\(real, sizeof real, "%s-bin", exe\) >= \(int\)sizeof real/);
    expect((sh.match(/>= \(int\)sizeof/g) ?? []).length).toBe(4);
    expect(sh).toContain("path too long");
    expect(sh).toContain("chmod(rig, 0700); chmod(run, 0700); chmod(src, 0700);");
    expect(sh.indexOf("path too long")).toBeLessThan(sh.indexOf("chdir(run)"));
  });
  it("signs the real binary and the bundle with the SO Debug cert only", () => {
    expect(sh).toContain('codesign --force --sign "$CERT" --entitlements "$ENT" "$APP/Contents/MacOS/$EXE-bin"');
    expect(sh).toContain('codesign --force --deep --sign "$CERT" --entitlements "$ENT" "$APP"');
  });
  it("leaves the Handy core export untouched (strip-check s07)", () => {
    expect(lib).toContain('"../src/bindings.ts",');
    expect(lib).toContain('.expect("Failed to export typescript bindings")');
  });
});
