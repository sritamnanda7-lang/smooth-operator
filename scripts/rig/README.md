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

Setup: `cd scripts/rig && npm ci --ignore-scripts` (playwright-core pinned exactly; no browser download).

Unverified until the Mac (spike S2): the page selectors in `checks/*.mjs` and `checks/cleanup.mjs`, the JXA digest in
`macstate.js` (pass a per-run salt: `osascript -l JavaScript macstate.js <salt>`), `open --env`, and the log path in `run.sh`. F9 needs the extension popup already open: the rig may not open pages.
