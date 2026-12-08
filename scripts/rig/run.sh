#!/usr/bin/env bash
# SPDX-License-Identifier: FSL-1.1-MIT
# R3 (draft/rig-plan.md): the rig driver. Preflight, then launch the debug app and send typed phrases through the
# step-3 debug socket. There is NO approval path here and never will be: this script cannot approve anything.
# Usage:
#   run.sh preflight                       abort (exit 1) if real Chrome or the release app runs or port 47815 is busy
#   run.sh start <ext-dir>                 preflight, mark the run, caffeinate, launch SO Debug (brain fake unless SO_RIG_BRAIN=real)
#   run.sh say "<phrase>" [pattern]        send one phrase; wait for the next log line matching pattern (default "exec outcome=")
#   run.sh watch                           exit 1 if real Chrome is running (call it in a loop during a run)
#   run.sh logline                         print the app log's current line count (rows record it, then pass it as sinceLine)
#   run.sh logmark                         "<lines> <inode> <size>": pass them as sinceLine, ino, size so log checks can see a rotation
#   run.sh front <bundle id> | quit-app | stop     bring an app forward / quit the debug app / end the run
set -euo pipefail

REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
RIG=${SO_RIG_DIR:-$HOME/so-rig}
OVERLAY="$REPO/desktop/src-tauri/tauri.debug.json"
# Everything derived from the debug identifier in the overlay: nothing hard-coded to a path.
# The overlay path goes to node as an argument, never pasted into JavaScript source.
DEBUG_ID=$(node -e 'console.log(JSON.parse(require("fs").readFileSync(process.argv[1], "utf8")).identifier)' "$OVERLAY")
DATA_DIR="$HOME/Library/Application Support/$DEBUG_ID"
SOCK="$DATA_DIR/so-debug/input.sock"
LOG_FILE="$HOME/Library/Logs/$DEBUG_ID/smooth-operator.log"
APP="$REPO/desktop/src-tauri/target/debug/bundle/macos/SO Debug.app"
TEST_BROWSER_APP="$RIG/SO Test Browser.app"
REAL_CHROME_ID="com.google.Chrome"
CFT_ID="com.google.chrome.for.testing"
WRAPPER_ID="com.sritamnanda.smoothoperator.testbrowser"
EXIT_WATCH=4                             # the process watch tripped (real Chrome started): distinct from every other failure
RELEASE_ID="com.sritamnanda.smoothoperator"
PORT=47815
PIDFILE="$RIG/run.pids"

# The braces take the failing `< file` redirect inside the 2>/dev/null: a missing log is 0 lines, silently.
lines_of_log() { local n; n=$({ wc -l < "$LOG_FILE"; } 2>/dev/null | tr -d ' '); echo "${n:-0}"; }

running() { [ -n "$(lsappinfo find "bundleid=$1" 2>/dev/null)" ]; }   # by bundle id, never by name

preflight() {
  local bad=0
  if running "$REAL_CHROME_ID"; then echo "preflight: real Chrome ($REAL_CHROME_ID) is running: quit it" >&2; bad=1; fi
  if running "$RELEASE_ID"; then echo "preflight: the release Smooth Operator is running: quit it" >&2; bad=1; fi
  if lsof -nP -iTCP:"$PORT" -sTCP:LISTEN >/dev/null 2>&1; then echo "preflight: port $PORT is busy" >&2; bad=1; fi
  [ "$bad" = 0 ] || exit 1
  echo "preflight ok"
}

watch_chrome() {
  if running "$REAL_CHROME_ID"; then
    echo "WATCH: real Chrome started during the run: abort" >&2
    stop >/dev/null 2>&1 || true         # end the run first: marker, caffeinate, debug app, test browser
    exit "$EXIT_WATCH"
  fi
  echo "watch ok: real Chrome not running"
}

start() {
  local ext=${1:?usage: run.sh start <ext-dir>}
  [ -d "$ext" ] || { echo "run: no such extension dir: $ext" >&2; exit 2; }
  [ -d "$APP" ] || { echo "run: build the debug app first: scripts/rig/build-debug.sh" >&2; exit 2; }
  [ -d "$TEST_BROWSER_APP" ] || { echo "run: build the test browser first: scripts/rig/browser.sh build" >&2; exit 2; }
  node "$REPO/scripts/rig/lint-readonly.mjs" >/dev/null || { echo "run: read-only lint failed: no run" >&2; exit 1; }
  preflight
  umask 077
  mkdir -p "$RIG"; chmod 700 "$RIG"
  # From here on, any failed or aborted start ends the run: no marker, no caffeinate, no app left behind.
  trap 'rc=$?; [ "$rc" = 0 ] || stop >/dev/null 2>&1 || true' EXIT
  prune_shots
  printf '%s\n' "$ext" > "$RIG/ext-dir"
  : > "$RIG/rig-run"                     # tells the wrapper to open the debug port (rig launches only)
  caffeinate -dimsu </dev/null >/dev/null 2>&1 &   # detached: a caller reading our output never waits on it; `stop` kills it
  echo $! > "$PIDFILE"
  # SO_TEST_BROWSER points at the wrapper (debug builds only); the other flags are the step-3/step-4 debug switches.
  local logbefore; logbefore=$(lines_of_log)
  open -n "$APP" --env SO_DEBUG_INPUT=1 --env SO_BRAIN_FAKE="$([ "${SO_RIG_BRAIN:-fake}" = real ] && echo 0 || echo 1)" --env SO_TEST_BROWSER="$TEST_BROWSER_APP"
  local i
  for i in $(seq 1 60); do [ -S "$SOCK" ] && break; sleep 0.5; done
  [ -S "$SOCK" ] || { echo "run: debug socket did not appear at $SOCK" >&2; exit 1; }
  # No phrase before the app says it accepted the test browser: if it rejected the value (or never said), abort.
  local seen=""
  for i in $(seq 1 60); do
    seen=$(tail -n +"$((logbefore + 1))" "$LOG_FILE" 2>/dev/null | grep -oE -m1 'test_browser=(active|rejected)' || true)
    [ -n "$seen" ] && break
    sleep 0.5
  done
  [ "$seen" = "test_browser=active" ] || { echo "run: the app did not report test_browser=active (saw '${seen:-nothing}'): aborting" >&2; exit 1; }
  trap - EXIT
  echo "started; socket ready; test_browser=active"
}

say_phrase() {
  local phrase=${1:?usage: run.sh say <phrase> [pattern]} pattern=${2:-exec outcome=}
  # Bytes, not characters: the socket limit is 200 bytes.
  [ "$(printf '%s' "$phrase" | wc -c | tr -d ' ')" -le 200 ] || { echo "run: phrase over 200 bytes" >&2; exit 2; }
  [ -S "$SOCK" ] || { echo "run: no socket (is the app running?)" >&2; exit 1; }
  watch_chrome >/dev/null
  local before; before=$(lines_of_log)
  local t0; t0=$(python3 -c 'import time; print(int(time.time()*1000))')
  local reply; reply=$(printf '%s\n' "$phrase" | nc -U "$SOCK" -w 3 || true)
  [ "$reply" = "ok" ] || { echo "run: socket answered '$reply'" >&2; exit 1; }
  local deadline=$((SECONDS + ${SO_RIG_TIMEOUT:-60}))
  while [ "$SECONDS" -lt "$deadline" ]; do
    watch_chrome >/dev/null
    # Print only the matching metric line (integers), never any other log text.
    if line=$(tail -n +"$((before + 1))" "$LOG_FILE" 2>/dev/null | grep -m1 -E "$pattern"); then
      local t1; t1=$(python3 -c 'import time; print(int(time.time()*1000))')
      echo "$line" | grep -oE '[a-z_]+=[0-9]+' | tr '\n' ' '; echo "wall_ms=$((t1 - t0))"
      return 0
    fi
    sleep 0.3
  done
  echo "run: timed out waiting for /$pattern/" >&2
  exit 3
}

pid_of() { lsappinfo info -only pid "$(lsappinfo find "bundleid=$1")" 2>/dev/null | grep -oE '[0-9]+' | head -n 1 || true; }

# Only the Chrome for Testing, the wrapper and the debug app can be brought forward. `open -b` needs no Automation prompt.
front() {
  local id=${1:?usage: run.sh front <bundle id>}
  case "$id" in
    "$CFT_ID"|"$WRAPPER_ID"|"$DEBUG_ID") open -b "$id" ;;
    *) echo "run: front refuses $id (allowed: Chrome for Testing, the test browser wrapper, the debug app)" >&2; exit 2 ;;
  esac
}

# Ends the debug app by its own process id (found by bundle id): no Apple events, so no Automation prompt.
quit_app() {
  local pid; pid=$(pid_of "$DEBUG_ID")
  [ -z "$pid" ] || kill -TERM "$pid" 2>/dev/null || true
}

# Screenshots live 30 days (done-when 6).
prune_shots() { [ -d "$RIG/shots" ] || return 0; find "$RIG/shots" -type f -mtime +30 -delete; }

stop() {
  quit_app
  "$REPO/scripts/rig/browser.sh" quit
  rm -f "$RIG/ext-dir"                   # the next launch falls back to the default extension
  rm -f "$RIG/rig-run"                   # port closes with the browser; marker gone so the next launch has no port
  [ -f "$PIDFILE" ] && kill "$(cat "$PIDFILE")" 2>/dev/null || true
  rm -f "$PIDFILE"
  prune_shots
  echo "stopped"
}

# Read-only: how many lines the app log has now (an integer). log_check.mjs takes it as sinceLine.
logline() { lines_of_log; }
# Same, plus the file's inode and size: "<lines> <ino> <size>" (macOS stat). log_check.mjs uses ino/size to see a rotation.
logmark() { echo "$(lines_of_log) $(stat -f '%i %z' "$LOG_FILE" 2>/dev/null || echo '0 0')"; }

case "${1:-}" in
  logline) logline ;;
  logmark) logmark ;;
  preflight) preflight ;;
  start) shift; start "$@" ;;
  say) shift; say_phrase "$@" ;;
  watch) watch_chrome ;;
  front) shift; front "$@" ;;
  quit-app) quit_app ;;
  stop) stop ;;
  *) echo "usage: $0 logline|logmark|preflight|start <ext-dir>|say <phrase> [pattern]|watch|front <bundle id>|quit-app|stop" >&2; exit 2 ;;
esac
