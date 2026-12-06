#!/usr/bin/env bash
# SPDX-License-Identifier: FSL-1.1-MIT
# R1 (draft/rig-plan.md): builds ~/so-rig/"SO Test Browser.app", a wrapper that always starts Chrome for Testing
# (CfT, exact pinned version, SHA-256 checked) with a private profile and the extension under test.
# Usage: scripts/rig/browser.sh build | port | quit | paths
#   build  download CfT (once), verify the hash, make the wrapper app
#   port   print the DevTools port of the running test browser (from DevToolsActivePort)
#   quit   quit the test browser by bundle id (never touches real Chrome)
# The wrapper adds --remote-debugging-port=0 ONLY while the file ~/so-rig/rig-run exists (run.sh creates and
# removes it), and ALWAYS loads the extension: this repo's chrome-extension/, or the folder named on the single line
# of ~/so-rig/ext-dir when run.sh wrote one. The wrapper is signed with the local "SO Debug" cert (never the release
# cert). Its main executable is a compiled stub (needs clang) that runs Contents/Resources/so-test-browser.sh.
set -euo pipefail

# ---- PIN THESE TWO BEFORE THE FIRST BUILD (founder-approved pins, plan Q3). The script refuses to run with
# ---- the placeholders. Version list: https://googlechromelabs.github.io/chrome-for-testing/
CFT_VERSION="158.0.8127.107"      # e.g. a full x.y.z.w stable version
CFT_SHA256="e4d6b2ed13ff288fc7500bb6e7398a20c173e74457f8514c0fb930811952f300"   # shasum -a 256 of the zip, 64 hex chars
# ----------------------------------------------------------------------------------------------------------

RIG=${SO_RIG_DIR:-$HOME/so-rig}
APP="$RIG/SO Test Browser.app"
PROFILE="$RIG/profile"
CFT_DIR="$RIG/cft"
WRAPPER_ID="com.sritamnanda.smoothoperator.testbrowser"
CFT_ID="com.google.chrome.for.testing"
CERT="SO Debug"
EXT_DEFAULT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)/chrome-extension"
CFT_URL="https://storage.googleapis.com/chrome-for-testing-public/$CFT_VERSION/mac-arm64/chrome-mac-arm64.zip"

private_dir() { mkdir -p "$1"; chmod 700 "$1"; }

check_pins() {
  case "$CFT_VERSION" in PIN_ME*|"") echo "browser.sh: set CFT_VERSION at the top of this script" >&2; exit 2;; esac
  case "$CFT_SHA256" in PIN_ME*|"") echo "browser.sh: set CFT_SHA256 at the top of this script" >&2; exit 2;; esac
  [[ "$CFT_VERSION" =~ ^[0-9]+(\.[0-9]+){3}$ ]] || { echo "browser.sh: CFT_VERSION must look like 1.2.3.4" >&2; exit 2; }
  [[ "$CFT_SHA256" =~ ^[0-9a-f]{64}$ ]] || { echo "browser.sh: CFT_SHA256 must be 64 lowercase hex chars" >&2; exit 2; }
}

build() {
  check_pins
  [ -f "$EXT_DEFAULT/manifest.json" ] || { echo "browser.sh: no extension at $EXT_DEFAULT" >&2; exit 2; }
  security find-identity -p codesigning 2>/dev/null | grep -q "\"$CERT\"" \
    || { echo "browser.sh: no \"$CERT\" code-signing cert; make it first (see build-debug.sh). Nothing built." >&2; exit 3; }
  umask 077
  private_dir "$RIG"; private_dir "$PROFILE"; private_dir "$RIG/shots"
  local zip="$CFT_DIR/cft-$CFT_VERSION.zip" bin
  if [ ! -d "$CFT_DIR/$CFT_VERSION" ]; then
    private_dir "$CFT_DIR"
    curl --fail --silent --show-error --location --output "$zip" "$CFT_URL"
    local got; got=$(shasum -a 256 "$zip" | cut -d' ' -f1)
    if [ "$got" != "$CFT_SHA256" ]; then rm -f "$zip"; echo "browser.sh: SHA-256 mismatch (got $got): zip deleted" >&2; exit 1; fi
    mkdir -p "$CFT_DIR/$CFT_VERSION"
    ditto -x -k "$zip" "$CFT_DIR/$CFT_VERSION"
  fi
  bin=$(find "$CFT_DIR/$CFT_VERSION" -path '*Contents/MacOS/Google Chrome for Testing' -type f | head -n 1)
  [ -n "$bin" ] || { echo "browser.sh: CfT binary not found after unzip" >&2; exit 1; }

  rm -rf "$APP"
  mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
  cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>$WRAPPER_ID</string>
<key>CFBundleName</key><string>SO Test Browser</string>
<key>CFBundleExecutable</key><string>so-test-browser</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>LSUIElement</key><false/>
</dict></plist>
PLIST
  # Launch script: flags are fixed here; only an extension-folder override and the debug-port switch come from files.
  cat > "$APP/Contents/Resources/so-test-browser.sh" <<LAUNCH
#!/bin/bash
RIG="$RIG"
FLAGS=(--user-data-dir="\$RIG/profile" --no-first-run --no-default-browser-check)
EXT="$EXT_DEFAULT"
if [ -f "\$RIG/ext-dir" ]; then EXT="\$(head -n 1 "\$RIG/ext-dir")"; fi
FLAGS+=(--load-extension="\$EXT")
if [ -f "\$RIG/rig-run" ]; then FLAGS+=(--remote-debugging-port=0); fi
exec "$bin" "\${FLAGS[@]}" "\$@"
LAUNCH
  chmod 755 "$APP/Contents/Resources/so-test-browser.sh"
  # macOS 26 LaunchServices refuses a bundle whose main executable is a script (open: error -10669), so the main
  # executable is a tiny compiled stub that execs the script above with the same arguments.
  clang -O2 -Wall -Werror -x c -o "$APP/Contents/MacOS/so-test-browser" - <<'STUB'
#include <libgen.h>
#include <mach-o/dyld.h>
#include <stdio.h>
#include <unistd.h>
int main(int argc, char **argv) {
  char exe[4096], script[4200];
  uint32_t n = sizeof exe;
  if (argc < 1 || _NSGetExecutablePath(exe, &n) != 0) return 1;
  snprintf(script, sizeof script, "%s/../Resources/so-test-browser.sh", dirname(exe));
  argv[0] = script;
  execv(script, argv);
  perror("so-test-browser: execv");
  return 1;
}
STUB
  codesign --force --sign "$CERT" "$APP"
  local info; info=$(codesign -dvv "$APP" 2>&1)
  grep -q "^Authority=$CERT\$" <<<"$info" || { echo "browser.sh: wrapper is not signed by $CERT" >&2; exit 1; }
  echo "built $APP (CfT $CFT_VERSION)"
}

port() {
  local f="$PROFILE/DevToolsActivePort"
  [ -f "$f" ] || { echo "browser.sh: no DevToolsActivePort (test browser not started by the rig?)" >&2; exit 1; }
  head -n 1 "$f"
}

quit_browser() {
  # By bundle id only. Real Chrome (com.google.Chrome) is never addressed.
  # Found by bundle id, ended by process id: no Apple events, so no Automation prompt.
  local pid; pid=$(lsappinfo info -only pid "$(lsappinfo find "bundleid=$CFT_ID")" 2>/dev/null | grep -oE '[0-9]+' | head -n 1 || true)
  [ -z "$pid" ] || kill -TERM "$pid" 2>/dev/null || true
}

case "${1:-}" in
  build) build ;;
  port) port ;;
  quit) quit_browser ;;
  paths) echo "$APP"; echo "$PROFILE" ;;
  *) echo "usage: $0 build|port|quit|paths" >&2; exit 2 ;;
esac
