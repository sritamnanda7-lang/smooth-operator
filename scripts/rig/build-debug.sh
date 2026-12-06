#!/usr/bin/env bash
# SPDX-License-Identifier: FSL-1.1-MIT
# R8 (draft/rig-plan.md): build the DEBUG app under its own identity and sign it with the local-only "SO Debug"
# self-signed certificate. Never uses, reads or mentions the release certificate or its keys.
# Usage: scripts/rig/build-debug.sh      (macOS; run from anywhere inside the repo)
set -euo pipefail

CERT="SO Debug"
DEBUG_ID="com.sritamnanda.smoothoperator.debug"
REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
DESKTOP="$REPO/desktop"
OVERLAY="src-tauri/tauri.debug.json"
APP="$DESKTOP/src-tauri/target/debug/bundle/macos/SO Debug.app"

# The identity is fixed here on purpose: no env override, so it cannot be pointed at the release certificate.
[ "$CERT" = "SO Debug" ] || { echo "build-debug: refusing: certificate must be SO Debug" >&2; exit 2; }

# The overlay must say what we expect before we build with it.
ID_IN_FILE=$(node -e 'console.log(JSON.parse(require("fs").readFileSync(process.argv[1], "utf8")).identifier)' "$DESKTOP/$OVERLAY")
[ "$ID_IN_FILE" = "$DEBUG_ID" ] || { echo "build-debug: $OVERLAY identifier is '$ID_IN_FILE', expected $DEBUG_ID" >&2; exit 2; }

if ! security find-identity -p codesigning 2>/dev/null | grep -q "\"$CERT\""; then
  cat >&2 <<MSG
build-debug: no code-signing certificate named "$CERT" in your keychains. Nothing was built or changed.
Create it once (this is a local-only test certificate, separate from the release one):
  1. Open Keychain Access > menu Keychain Access > Certificate Assistant > Create a Certificate...
  2. Name: SO Debug    Identity Type: Self Signed Root    Certificate Type: Code Signing
  3. Create. It lands in the "login" keychain. Do not export it.
Then run this script again. (First signing may ask for your Mac password: click Always Allow.)
MSG
  exit 3
fi

cd "$DESKTOP"
bun run tauri build --debug --bundles app --config "$OVERLAY"

[ -d "$APP" ] || { echo "build-debug: expected $APP after the build" >&2; exit 1; }

# Launcher: a double-clicked app starts in "/" (read-only), where the debug build's cwd-relative bindings export
# panics. The bundle's main executable becomes a compiled stub that chdir()s to a writable rig folder (so the export
# lands in ~/so-rig/src/) and execv()s the real binary: exec, not spawn, so the process stays the app's own.
EXE=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$APP/Contents/Info.plist")
mv "$APP/Contents/MacOS/$EXE" "$APP/Contents/MacOS/$EXE-bin"
clang -O2 -Wall -Werror -x c -o "$APP/Contents/MacOS/$EXE" - <<'STUB'
#include <libgen.h>
#include <mach-o/dyld.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/stat.h>
#include <unistd.h>
int main(int argc, char **argv) {
  char exe[4096], real[4200], rig[1024], run[1100], src[1100];
  uint32_t n = sizeof exe;
  const char *home = getenv("HOME");
  if (argc < 1 || !home || _NSGetExecutablePath(exe, &n) != 0) return 1;
  if (snprintf(real, sizeof real, "%s-bin", exe) >= (int)sizeof real ||
      snprintf(rig, sizeof rig, "%s/so-rig", home) >= (int)sizeof rig ||
      snprintf(run, sizeof run, "%s/run", rig) >= (int)sizeof run ||
      snprintf(src, sizeof src, "%s/src", rig) >= (int)sizeof src) { fprintf(stderr, "so-debug: path too long\n"); return 1; }
  mkdir(rig, 0700); mkdir(run, 0700); mkdir(src, 0700);
  chmod(rig, 0700); chmod(run, 0700); chmod(src, 0700);
  if (chdir(run) != 0) { perror("so-debug: chdir"); return 1; }
  argv[0] = real;
  execv(real, argv);
  perror("so-debug: execv");
  return 1;
}
STUB

ENT="$DESKTOP/src-tauri/Entitlements.plist"
[ -f "$ENT" ] || { echo "build-debug: missing $ENT" >&2; exit 1; }
# The real binary is signed on its own first (it is not the main executable any more), then the bundle.
codesign --force --sign "$CERT" --entitlements "$ENT" "$APP/Contents/MacOS/$EXE-bin"
codesign --force --deep --sign "$CERT" --entitlements "$ENT" "$APP"

# Verify what T4 promises: debug bundle id and the SO Debug certificate, not the release ones.
GOT_ID=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$APP/Contents/Info.plist")
[ "$GOT_ID" = "$DEBUG_ID" ] || { echo "build-debug: built bundle id is '$GOT_ID'" >&2; exit 1; }
SIGN_INFO=$(codesign -dvv "$APP" 2>&1)
echo "$SIGN_INFO" | grep -q "^Authority=$CERT\$" || { echo "build-debug: app is not signed by $CERT" >&2; exit 1; }
if echo "$SIGN_INFO" | grep -q "Smooth Operator Self-Signed"; then echo "build-debug: signed with the release certificate: deleting nothing, stop" >&2; exit 1; fi
codesign --verify --deep --strict "$APP"
echo "built and signed: $APP ($DEBUG_ID, cert $CERT)"
