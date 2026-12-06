// SPDX-License-Identifier: FSL-1.1-MIT
// SO Debug is opened by LaunchServices (cwd "/", read-only): the debug-only bindings export must use an absolute
// path and must not panic, or the app dies on launch (rig run.sh uses `open -n`).
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

const lib = readFileSync(join(import.meta.dirname, "..", "..", "..", "desktop", "src-tauri", "src", "lib.rs"), "utf8");

describe("debug bindings export", () => {
  it("writes to an absolute path from CARGO_MANIFEST_DIR, never a cwd-relative one", () => {
    expect(lib).toContain('concat!(env!("CARGO_MANIFEST_DIR"), "/../src/bindings.ts")');
    expect(lib).not.toMatch(/^\s*"\.\.\/src\/bindings\.ts",?$/m);
  });
  it("logs a failed export instead of panicking", () => {
    expect(lib).not.toContain('.expect("Failed to export typescript bindings")');
    expect(lib).toContain("typescript bindings not exported");
  });
});
