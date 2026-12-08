#!/usr/bin/env bash
# SPDX-License-Identifier: FSL-1.1-MIT
# M8 hook (step 7a): measure the RUNNING debug app with scripts/idle-ram.sh while it is idle after a task, or while a
# review waits. Prints numbers only. The app must already be running (run.sh start); this script launches nothing,
# sends no phrase and has no approval path.
# Usage: scripts/rig/idle-hook.sh <state> [wait seconds, default 300]      state: after_task | approval_pending
# A debug build is bigger than the release build: a number over 150 MB here is "re-measure on the release build"
# (founder, G2), not a verdict. Override the app: SO_RIG_IDLE_APP="/path/Smooth Operator.app" SO_EXE_NAME=smooth-operator
set -euo pipefail
STATE=${1:?usage: idle-hook.sh after_task|approval_pending [wait seconds]}
case "$STATE" in after_task|approval_pending) ;; *) echo "idle-hook: unknown state '$STATE'" >&2; exit 2 ;; esac
WAIT=${2:-300}
[[ "$WAIT" =~ ^[1-9][0-9]{0,2}$ ]] || { echo "idle-hook: wait must be whole seconds (1..999)" >&2; exit 2; }
REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
APP=${SO_RIG_IDLE_APP:-$REPO/desktop/src-tauri/target/debug/bundle/macos/SO Debug.app}
[ -d "$APP" ] || { echo "idle-hook: no app at $APP" >&2; exit 2; }
echo "idle-hook: state=$STATE wait=${WAIT}s"
# Attach mode: the app is already running, so its WebKit helpers pre-date idle-ram.sh's snapshot; SO_WEBKIT_ALL=1
# counts them (rig machine: no other WebKit app open). No WebKit line in the output = the webview was not counted.
# The debug bundle's process is "smooth-operator-bin" (found on the Mac, 2026-12-08); override with SO_EXE_NAME.
OUT=$(SO_EXE_NAME="${SO_EXE_NAME:-smooth-operator-bin}" SO_WEBKIT_ALL=1 SO_WAIT="$WAIT" SO_CPU_WINDOW="${SO_CPU_WINDOW:-60}" "$REPO/scripts/idle-ram.sh" "$APP") && rc=0 || rc=$?
printf '%s\n' "$OUT"
printf '%s\n' "$OUT" | grep -q 'WebKit' || { echo "idle-hook: no WebKit helper counted: the webview is missing from the total, do not trust it" >&2; exit 4; }
exit "$rc"
