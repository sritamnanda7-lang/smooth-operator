<!-- SPDX-License-Identifier: FSL-1.1-MIT -->
# Test rig (draft/rig-plan.md)

Runs the scriptable manual rows on a Mac with a test browser and a test Google account. Never real Chrome.

| File | Plan | What |
|---|---|---|
| `browser.sh` | R1 | builds `~/so-rig/SO Test Browser.app` (Chrome for Testing, always loads `chrome-extension/`, signed with the local "SO Debug" cert). **Pin `CFT_VERSION` and `CFT_SHA256` at its top first.** |
| `build-debug.sh` | R8 | builds + signs `SO Debug.app` with the local "SO Debug" cert (prints how to make it if missing) |
| `run.sh` | R3 | preflight, launch, typed phrases, process watch, quit/front by bundle id. No approval path |
| `macstate.js`, `lib/macstate.mjs` | R5 | frontmost app, cursor, clipboard change count + digest (never text) |
| `speech.sh` | R6 | `say` -> STT bench -> WER |
| `checks/*.mjs`, `lint-readonly.mjs` | R4 | read-only CDP checks; only `checks/cleanup.mjs` may change a page |
| `suites/step6.json`, `report.mjs` | R7 | rows F2-F10, V1-V5 and the run report |
| `suites/step7a.json`, `suite-check.mjs` | R7 | step 7a rows (M2-M8, F5, F7, F9, F12, V1-V5 AUTO; the rest SPOT/GATE). `node suite-check.mjs step7a` validates a suite by name |
| `log-check.mjs`, `lib/logcheck.mjs` | 7a | read-only app-log / activity-file checks (M2-M6, F9): counts and codes only, never log text |
| `idle-hook.sh` | 7a M8 | `idle-ram.sh` on the running debug app: `idle-hook.sh after_task` / `approval_pending` |

Setup: `cd scripts/rig && npm ci --ignore-scripts` (playwright-core pinned exactly; no browser download).

Unverified until the Mac (spike S2): the page selectors in `checks/*.mjs` and `checks/cleanup.mjs`, the JXA digest in
`macstate.js` (pass a per-run salt: `osascript -l JavaScript macstate.js <salt>`), `open --env`, and the log path in `run.sh`. F9 needs the extension popup already open: the rig may not open pages.

## Step 7a suite (suites/step7a.json)
No approval path: rows that need Fn+Enter / Fn+Esc are SPOT. Per AUTO row the runner: `run.sh logline` (mark), then `run.sh say "<phrase>" "<pattern>"` per phrase (the row's `patterns`), then the row's checks
(`node checks/run-check.mjs <id> '<params>'`, `node log-check.mjs <id> '{"sinceLine":N,...}'`), then `epilogue` phrases, then cleanup (`SO_RIG_TEST_ACCOUNT=... node checks/cleanup.mjs delete_saved_event '{"y":..,"m":..,"d":..,"title":".."}'`).
Invariant rows (M5, M6, F12) run after M2-F9. M8 takes about 11 minutes (two 300 s idle waits). Unverified until the Mac: the exec `res=` patterns in the suite, the `delete_saved_event` selectors, `none_open`/`cal_saved`, and the debug app's executable name for `idle-ram.sh` (`SO_EXE_NAME`).
