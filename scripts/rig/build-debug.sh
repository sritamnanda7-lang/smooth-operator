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
ENT="$DESKTOP/src-tauri/Entitlements.plist"
if [ -f "$ENT" ]; then
  codesign --force --deep --sign "$CERT" --entitlements "$ENT" "$APP"
else
  codesign --force --deep --sign "$CERT" "$APP"
fi

# Verify what T4 promises: debug bundle id and the SO Debug certificate, not the release ones.
GOT_ID=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$APP/Contents/Info.plist")
[ "$GOT_ID" = "$DEBUG_ID" ] || { echo "build-debug: built bundle id is '$GOT_ID'" >&2; exit 1; }
SIGN_INFO=$(codesign -dvv "$APP" 2>&1)
echo "$SIGN_INFO" | grep -q "^Authority=$CERT\$" || { echo "build-debug: app is not signed by $CERT" >&2; exit 1; }
if echo "$SIGN_INFO" | grep -q "Smooth Operator Self-Signed"; then echo "build-debug: signed with the release certificate: deleting nothing, stop" >&2; exit 1; fi
codesign --verify --deep --strict "$APP"
echo "built and signed: $APP ($DEBUG_ID, cert $CERT)"
