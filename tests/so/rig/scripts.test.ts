// SPDX-License-Identifier: FSL-1.1-MIT
// Rig scripts: static promises of the shell tooling, the CLIs, and the dependency pin. The shell scripts need a Mac to
// run; here they are parsed (bash -n) and read for the safety properties the plan promises (R1, R3, R6, R8, T4).
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { CDP_CHECKS } from "../../../scripts/rig/lib/suite.mjs";

const ROOT = join(import.meta.dirname, "..", "..", "..");
const RIG = join(ROOT, "scripts", "rig");
const read = (f: string) => readFileSync(join(RIG, f), "utf8");
/** Source without comment lines, so a comment saying "never X" does not trip a ban on X. */
const code = (f: string) => read(f).split("\n").filter((l) => !l.trim().startsWith("#")).join("\n");
const SH = ["browser.sh", "build-debug.sh", "run.sh", "speech.sh"];

describe("every rig shell script", () => {
  for (const f of SH) {
    it(`${f}: SPDX header, strict mode, parses, executable`, () => {
      expect(read(f).split("\n").slice(0, 3).join("\n")).toContain("SPDX-License-Identifier: FSL-1.1-MIT");
      expect(read(f)).toContain("set -euo pipefail");
      execFileSync("bash", ["-n", join(RIG, f)]);
      expect(execFileSync("stat", ["-c", "%a", join(RIG, f)]).toString().trim()).toMatch(/^[75][57][57]$/);
    });
    it(`${f}: works with the bash 3.2 that macOS ships (no mapfile, no associative arrays)`, () => {
      expect(code(f)).not.toMatch(/\bmapfile\b|\breadarray\b|declare -A|\$\{[^}]*,,\}|\$\{[^}]*\^\^\}/);
    });
    it(`${f}: never touches the release signing material`, () => {
      for (const bad of ["Smooth Operator Self-Signed", ".so-keys", "Smooth Operator signing key", "so-keys-backup"]) {
        // build-debug.sh may NAME the release cert in one negative guard (a grep that stops the build), nowhere else.
        const lines = read(f).split("\n").filter((l) => l.includes(bad));
        for (const l of lines) expect(f === "build-debug.sh" && /^if echo "\$SIGN_INFO" \| grep -q/.test(l.trim()), `${f}: ${l}`).toBe(true);
      }
    });
  }
});

describe("browser.sh (R1)", () => {
  const c = code("browser.sh");
  it("has clearly marked pin placeholders and refuses to build with them", () => {
    expect(read("browser.sh")).toMatch(/PIN THESE TWO/);
    expect(c).toMatch(/CFT_VERSION="PIN_ME/);
    expect(c).toMatch(/CFT_SHA256="PIN_ME/);
    expect(c).toMatch(/PIN_ME\*\|""\) echo [^\n]*exit 2/);
  });
  it("verifies the download with SHA-256 and deletes the zip on mismatch", () => {
    expect(c).toContain("shasum -a 256");
    expect(c).toMatch(/!= "\$CFT_SHA256"[\s\S]*rm -f "\$zip"[\s\S]*exit 1/);
  });
  it("makes the profile and rig folders private (0700) and uses the wrapper bundle id", () => {
    expect(c).toContain("chmod 700");
    expect(c).toContain('mkdir -p "$1"; chmod 700 "$1"');
    expect(c).toContain("com.sritamnanda.smoothoperator.testbrowser");
  });
  it("wrapper flags: private profile, extension from a file, debug port 0 only while a rig run is marked", () => {
    expect(c).toContain('--user-data-dir="\\$RIG/profile"');
    expect(c).toContain("--load-extension=");
    expect(c).toMatch(/if \[ -f "\\\$RIG\/rig-run" \]; then FLAGS\+=\(--remote-debugging-port=0\)/);
    expect((c.match(/--remote-debugging-port/g) ?? []).length).toBe(1);
  });
  it("reads the port from DevToolsActivePort and quits by CfT bundle id only", () => {
    expect(c).toContain("DevToolsActivePort");
    expect(c).toContain('tell application id \\"$CFT_ID\\" to quit');
    expect(c).not.toMatch(/"com\.google\.Chrome"|killall|pkill|Google Chrome\.app/);
  });
  it("uses no flag that weakens the browser or hides the autoplay question (S1)", () => {
    for (const bad of ["--no-sandbox", "--disable-web-security", "--autoplay-policy", "--disable-site-isolation", "--enable-automation", "--headless", "--allow-running-insecure"]) expect(c.includes(bad), bad).toBe(false);
  });
});

describe("build-debug.sh (R8, T4)", () => {
  const c = code("build-debug.sh");
  it("builds with the overlay and the SO Debug certificate only", () => {
    expect(c).toContain('CERT="SO Debug"');
    expect(c).toContain("tauri.debug.json");
    expect(c).toMatch(/bun run tauri build --debug .*--config "\$OVERLAY"/);
    expect(c).toContain('--sign "$CERT"');
    expect(c).not.toMatch(/--sign "(?!\$CERT)/);
  });
  it("cannot be pointed at another certificate (no env override of CERT)", () => {
    expect(c).not.toMatch(/CERT=\$\{/);
    expect(c).not.toMatch(/SO_SIGN|SIGN_IDENTITY|APPLE_SIGNING/);
  });
  it("prints creation instructions and exits when the cert is missing, without creating one", () => {
    expect(c).toMatch(/find-identity -p codesigning/);
    expect(c).toMatch(/Certificate Assistant/);
    expect(c).toMatch(/exit 3/);
    for (const bad of ["security create-", "import ", "add-trusted-cert", "security delete", "-k login", "sudo"]) expect(c.includes(bad), bad).toBe(false);
  });
  it("verifies debug bundle id, authority and that the release cert was not used", () => {
    expect(c).toContain("com.sritamnanda.smoothoperator.debug");
    expect(c).toContain("Authority=$CERT");
    expect(c).toContain("CFBundleIdentifier");
    expect(c).toContain("codesign --verify");
  });
});

describe("run.sh (R3)", () => {
  const c = code("run.sh");
  it("preflight checks real Chrome and the release app by bundle id, and port 47815", () => {
    expect(c).toContain('REAL_CHROME_ID="com.google.Chrome"');
    expect(c).toContain('RELEASE_ID="com.sritamnanda.smoothoperator"');
    expect(c).toContain("lsappinfo find");
    expect(c).toMatch(/lsof -nP -iTCP:"\$PORT" -sTCP:LISTEN/);
    expect(c).toContain("PORT=47815");
    expect(c).toMatch(/\[ "\$bad" = 0 \] \|\| exit 1/);
  });
  it("starting a run runs preflight, the read-only lint and caffeinate before launching", () => {
    const start = c.split("start() {")[1].split("\n}\n")[0];
    const at = (s: string) => start.indexOf(s);
    expect(at("lint-readonly.mjs")).toBeGreaterThan(-1);
    expect(at("preflight")).toBeGreaterThan(-1);
    expect(at("caffeinate")).toBeGreaterThan(at("preflight"));
    expect(at("open -n")).toBeGreaterThan(at("caffeinate"));
  });
  it("derives the socket path from the debug identifier in the overlay, nothing hard-coded", () => {
    expect(c).toMatch(/DEBUG_ID=\$\(node -p "require\('\$OVERLAY'\)\.identifier"\)/);
    expect(c).toContain('SOCK="$DATA_DIR/so-debug/input.sock"');
    expect(c).toContain('DATA_DIR="$HOME/Library/Application Support/$DEBUG_ID"');
    expect(c).not.toMatch(/com\.sritamnanda\.smoothoperator\.debug/);
  });
  it("sets the debug switches and the test browser only on the debug app", () => {
    expect(c).toContain("--env SO_DEBUG_INPUT=1");
    expect(c).toContain("SO_BRAIN_FAKE=");
    expect(c).toContain('--env SO_TEST_BROWSER="$TEST_BROWSER_APP"');
  });
  it("has no approval path: no key presses, no UI scripting, no approve command", () => {
    for (const bad of ["keystroke", "key code", "System Events", "CGEvent", "cliclick", "osascript -l JavaScript", "approve", "Approve", "enigo"]) expect(c.includes(bad), bad).toBe(false);
  });
  it("addresses apps by bundle id only: no pkill/killall/open -a by name, never real Chrome", () => {
    expect(c).not.toMatch(/\bpkill\b|\bkillall\b|open -a|tell application "|Google Chrome/);
    expect(c).toContain('tell application id');
    // The real Chrome id is only ever asked "is it running?" (preflight and watch), never addressed.
    expect((c.match(/running "\$REAL_CHROME_ID"/g) ?? []).length).toBe(2);
    expect(c).not.toMatch(/(front|activate|quit|open)[^\n]*REAL_CHROME_ID/);
  });
  it("watches for real Chrome before every phrase and in the wait loop, and aborts", () => {
    const say = c.split("say_phrase() {")[1].split("\n}\n")[0];
    expect((say.match(/watch_chrome/g) ?? []).length).toBeGreaterThanOrEqual(2);
    expect(c).toMatch(/WATCH: real Chrome started during the run/);
  });
  it("prints only integers from the log, never other log text", () => {
    expect(c).toContain("grep -oE '[a-z_]+=[0-9]+'");
  });
  it("stop removes the run marker and quits the test browser", () => {
    const stop = c.split("stop() {")[1].split("\n}\n")[0];
    expect(stop).toContain('rm -f "$RIG/rig-run"');
    expect(stop).toContain("browser.sh\" quit");
  });
  it("limits a phrase to the socket's 200 bytes", () => {
    expect(c).toMatch(/-le 200/);
  });
});

describe("speech.sh (R6)", () => {
  const c = code("speech.sh");
  it("renders 16 kHz 16-bit mono WAV with say, 10 phrases from the suite", () => {
    expect(c).toContain("--data-format=LEI16@16000");
    expect(c).toContain("suites/step6.json");
    expect(c).toMatch(/-eq 10/);
  });
  it("deletes the WAVs (scratch dir removed on exit) and runs the existing bench", () => {
    expect(c).toMatch(/trap 'rm -rf "\$WORK"' EXIT/);
    expect(c).toContain("stt_bench -- --ignored");
  });
});

describe("package.json pin (plan Q3)", () => {
  const pkg = JSON.parse(read("package.json"));
  it("pins playwright-core exactly, with no range", () => {
    expect(pkg.dependencies["playwright-core"]).toMatch(/^\d+\.\d+\.\d+$/);
    expect(Object.keys(pkg.dependencies)).toEqual(["playwright-core"]);
    expect(pkg.devDependencies).toBeUndefined();
  });
  it("has a lockfile at the same version and integrity", () => {
    const lock = JSON.parse(read("package-lock.json"));
    expect(lock.packages["node_modules/playwright-core"].version).toBe(pkg.dependencies["playwright-core"]);
    expect(lock.packages["node_modules/playwright-core"].integrity).toMatch(/^sha512-/);
    expect(lock.packages[""].dependencies["playwright-core"]).toBe(pkg.dependencies["playwright-core"]);
  });
  it("is not pulled into the repo-root package or the app", () => {
    for (const f of ["package.json", "desktop/package.json"]) expect(readFileSync(join(ROOT, f), "utf8")).not.toContain("playwright-core");
  });
  it("README says to install with --ignore-scripts", () => {
    expect(read("README.md")).toContain("npm ci --ignore-scripts");
  });
});

describe("CLIs", () => {
  const tmp = () => mkdtempSync(join(tmpdir(), "rig-test-"));
  const node = (args: string[]) => spawnSync("node", args, { encoding: "utf8" });

  it("lint-readonly.mjs passes on the real checks", () => {
    const r = node([join(RIG, "lint-readonly.mjs")]);
    expect(r.status, r.stderr).toBe(0);
    expect(r.stdout).toMatch(/0 violation/);
  });
  it("lint-readonly.mjs fails on a check that clicks, and ignores a cleanup.mjs that clicks", () => {
    const d = tmp();
    try {
      writeFileSync(join(d, "cleanup.mjs"), `await page.click("x");\n`);
      writeFileSync(join(d, "good.mjs"), `const a = 1;\n`);
      expect(node([join(RIG, "lint-readonly.mjs"), d]).status).toBe(0);
      writeFileSync(join(d, "bad.mjs"), `const a = 1;\nawait page.locator("b").click();\n`);
      const r = node([join(RIG, "lint-readonly.mjs"), d]);
      expect(r.status).toBe(1);
      expect(r.stderr).toContain("bad.mjs:2");
    } finally {
      rmSync(d, { recursive: true });
    }
  });
  it("lint-readonly.mjs fails on an empty folder (a lint that checked nothing proves nothing)", () => {
    const d = tmp();
    try {
      expect(node([join(RIG, "lint-readonly.mjs"), d]).status).toBe(1);
    } finally {
      rmSync(d, { recursive: true });
    }
  });
  const run = {
    date: "2026-12-07", step: 6, os: "macOS 26.5.1 arm64", label: "debug/CfT/typed",
    rows: [{ row: "F2", result: "PASS", ms: 2100 }],
  };
  it("report.mjs writes markdown to the path it is given", () => {
    const d = tmp();
    try {
      writeFileSync(join(d, "run.json"), JSON.stringify(run));
      const r = node([join(RIG, "report.mjs"), join(d, "run.json"), join(d, "out.md")]);
      expect(r.status, r.stderr).toBe(0);
      expect(readFileSync(join(d, "out.md"), "utf8")).toContain("- OS: macOS 26.5.1 arm64");
    } finally {
      rmSync(d, { recursive: true });
    }
  });
  it("report.mjs refuses a non-.md target, a shots folder and a run without an OS", () => {
    const d = tmp();
    try {
      writeFileSync(join(d, "run.json"), JSON.stringify(run));
      expect(node([join(RIG, "report.mjs"), join(d, "run.json"), join(d, "out.txt")]).status).toBe(2);
      expect(node([join(RIG, "report.mjs"), join(d, "run.json"), "/home/x/so-rig/shots/a.md"]).status).toBe(2);
      writeFileSync(join(d, "noos.json"), JSON.stringify({ ...run, os: undefined }));
      const r = node([join(RIG, "report.mjs"), join(d, "noos.json"), join(d, "o.md")]);
      expect(r.status).toBe(1);
      expect(existsSync(join(d, "o.md"))).toBe(false);
    } finally {
      rmSync(d, { recursive: true });
    }
  });
  it("report.mjs --compare exits 0 for equal verdicts and 1 for different ones", () => {
    const d = tmp();
    try {
      writeFileSync(join(d, "a.json"), JSON.stringify(run));
      writeFileSync(join(d, "b.json"), JSON.stringify({ ...run, rows: [{ row: "F2", result: "PASS", ms: 9999 }] }));
      writeFileSync(join(d, "c.json"), JSON.stringify({ ...run, rows: [{ row: "F2", result: "FAIL" }] }));
      expect(node([join(RIG, "report.mjs"), "--compare", join(d, "a.json"), join(d, "b.json")]).status).toBe(0);
      expect(node([join(RIG, "report.mjs"), "--compare", join(d, "a.json"), join(d, "c.json")]).status).toBe(1);
    } finally {
      rmSync(d, { recursive: true });
    }
  });
  it("run-check.mjs knows exactly the CDP checks the suite schema names", () => {
    const m = /const IDS = \[([^\]]*)\]/.exec(read("checks/run-check.mjs"))![1];
    expect(m.split(",").map((s) => s.trim().replace(/"/g, "")).sort()).toEqual([...CDP_CHECKS].sort());
    expect(readdirSync(join(RIG, "checks")).filter((f) => f.endsWith(".mjs") && !f.startsWith("_") && f !== "run-check.mjs" && f !== "cleanup.mjs").map((f) => f.replace(".mjs", "")).sort()).toEqual([...CDP_CHECKS].sort());
  });
  it("every script parses with node --check", () => {
    const files = ["lint-readonly.mjs", "report.mjs", "macstate.js", ...readdirSync(join(RIG, "lib")).map((f) => `lib/${f}`), ...readdirSync(join(RIG, "checks")).map((f) => `checks/${f}`)];
    for (const f of files) expect(node(["--check", join(RIG, f)]).status, f).toBe(0);
  });
});
