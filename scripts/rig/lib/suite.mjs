// SPDX-License-Identifier: FSL-1.1-MIT
// Suite schema for the rig (plan R7). Pure validation; `suites/*.json` are data only (no secrets, no page text).

export const TAGS = ["AUTO", "SPOT", "GATE"];
export const BRAINS = ["fake", "real"];
export const CLEANUPS = ["event", "event_saved", "doc"];
/** CDP checks live in checks/<id>.mjs; mac checks are computed from macstate.js snapshots. */
export const CDP_CHECKS = ["yt_playing", "tab_reuse", "cal_fields", "doc_open", "popup_contrast", "no_navigation", "cal_saved", "none_open"];
export const MAC_CHECKS = ["front_is_test_browser", "cursor_unmoved", "clipboard_unchanged", "real_chrome_never_started", "front_unchanged"];
export const LOG_EXPECTS = ["fast_rule", "asks_question", "unsupported", "opened_or_not_found", "exec_done", "saved", "stopped_fast", "blocked"];
/** App-log / activity-file checks (checks/log_check.mjs, lib/logcheck.mjs): read files, never a page. */
export const LOG_CHECKS = ["activity_integers", "activity_has", "log_clean", "no_brain_line", "exec_res"];
/** Titles checks/cleanup.mjs will delete (its TEST_TITLES) and weekday names for `friday`-style dates. */
export const CLEANUP_TITLES = ["Review", "Sync", "Dentist"];
export const WEEKDAYS = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
export const HOOK_STATES = ["after_task", "approval_pending"];
export const KINDS = ["phrase", "invariant"];
export const PRES = ["none", "browser_quit", "youtube_tab_open"];
export const LABEL = "debug/CfT/typed";
const ROW_RE = /^(?:[FM]\d{1,2}|V[1-5])$/;
const MAX_PHRASE_BYTES = 200; // debug_input::MAX_LINE_BYTES

const isInt = (n) => Number.isInteger(n);

/** @returns {string[]} problems (empty = valid) */
export function validateSuite(suite) {
  const err = [];
  if (!suite || typeof suite !== "object") return ["suite is not an object"];
  if (suite.version !== 1) err.push("version must be 1");
  if (typeof suite.suite !== "string" || !suite.suite) err.push("suite name missing");
  if (!isInt(suite.step)) err.push("step must be an integer");
  if (!Array.isArray(suite.rows) || suite.rows.length === 0) return [...err, "rows must be a non-empty array"];
  const seen = new Set();
  suite.rows.forEach((r, i) => {
    const at = `rows[${i}]${r && r.row ? ` (${r.row})` : ""}`;
    if (!r || typeof r !== "object") { err.push(`${at}: not an object`); return; }
    if (!ROW_RE.test(r.row ?? "")) err.push(`${at}: row id must look like F2 or V1`);
    if (seen.has(r.row)) err.push(`${at}: duplicate row id`);
    seen.add(r.row);
    if (!TAGS.includes(r.tag)) err.push(`${at}: tag must be one of ${TAGS.join("/")}`);
    if (r.tag !== "AUTO") {
      // SPOT/GATE rows carry only id, tag and a reason (why the rig cannot run them).
      if (typeof r.reason !== "string" || r.reason.trim() === "") err.push(`${at}: ${r.tag} rows need a reason`);
      return;
    }
    if (!BRAINS.includes(r.brain)) err.push(`${at}: brain must be fake or real`);
    if (!isInt(r.timeoutMs) || r.timeoutMs < 1000 || r.timeoutMs > 600000) err.push(`${at}: timeoutMs must be an integer 1000..600000`);
    if (r.runs !== undefined && (!isInt(r.runs) || r.runs < 1 || r.runs > 20)) err.push(`${at}: runs must be an integer 1..20`);
    if (r.cleanup !== undefined && r.cleanup !== null && !CLEANUPS.includes(r.cleanup)) err.push(`${at}: cleanup must be event, doc or null`);
    if (r.brain === "real" && r.label !== LABEL) err.push(`${at}: real-brain rows must carry label "${LABEL}"`);
    const phrases = r.phrases ?? (r.phrase === undefined ? [] : [r.phrase]);
    if (r.phrase !== undefined && r.phrases !== undefined) err.push(`${at}: use phrase or phrases, not both`);
    if (r.kind !== undefined && !KINDS.includes(r.kind)) err.push(`${at}: kind must be phrase or invariant`);
    if (r.pre !== undefined && !PRES.includes(r.pre)) err.push(`${at}: pre must be one of ${PRES.join("/")}`);
    const perPhrase = r.perPhrase ?? [];
    if (r.kind === "invariant") {
      if (phrases.length || perPhrase.length) err.push(`${at}: an invariant row has no phrases`);
    } else if (phrases.length === 0 && perPhrase.length === 0) err.push(`${at}: needs a phrase`);
    // 7a: phrases sent after the row's checks (e.g. "stop" to drop a pending review), and idle-RAM hooks (M8).
    for (const [ei, p] of (r.epilogue ?? []).entries()) {
      if (typeof p !== "string" || p.trim() === "" || Buffer.byteLength(p, "utf8") > MAX_PHRASE_BYTES || /[\u0000-\u001f]/.test(p)) err.push(`${at}: epilogue[${ei}] is not a valid phrase`);
    }
    for (const [hi, h] of (r.hooks ?? []).entries()) {
      if (h?.id !== "idle_ram" || !HOOK_STATES.includes(h.state) || !isInt(h.afterPhrase) || h.afterPhrase < 0 || h.afterPhrase >= phrases.length) err.push(`${at}: hooks[${hi}] needs id idle_ram, a state and afterPhrase inside phrases`);
      else if (!isInt(h.waitS) || h.waitS < 1 || h.waitS > 600) err.push(`${at}: hooks[${hi}] waitS must be an integer 1..600`);
    }
    if (r.patterns !== undefined) {
      // One log pattern per phrase: `run.sh say <phrase> <pattern>` waits for the first line matching it.
      if (!Array.isArray(r.patterns) || r.patterns.length !== phrases.length) err.push(`${at}: patterns must be an array with one entry per phrase`);
      else for (const [pi, pat] of r.patterns.entries()) {
        let ok = typeof pat === "string" && pat !== "" && pat.length <= 80 && !/[\u0000-\u001f]/.test(pat);
        if (ok) { try { new RegExp(pat); } catch { ok = false; } }
        if (!ok) err.push(`${at}: patterns[${pi}] is not a short valid regular expression`);
      }
    }
    for (const cp of [r.cleanupParams, ...perPhrase.map((p) => p.cleanupParams)]) {
      if (cp === undefined) continue;
      const okTitle = CLEANUP_TITLES.includes(cp?.title);
      const okDay = (isInt(cp?.dayOffset) && cp.dayOffset >= 0 && cp.dayOffset <= 7) !== (WEEKDAYS.includes(cp?.weekday));
      if (!okTitle || !okDay) err.push(`${at}: cleanupParams need an allowlisted title and exactly one of dayOffset (0..7) or weekday`);
      // event_saved deletes by title AND start time (HH:MM, 24h), and resolveCleanupDate needs it for same-weekday dates.
      if (r.cleanup === "event_saved" && !/^([01]\d|2[0-3]):[0-5]\d$/.test(cp?.time ?? "")) err.push(`${at}: cleanupParams.time must be HH:MM (24h) for event_saved`);
    }
    if (r.minPasses !== undefined && (!isInt(r.minPasses) || r.minPasses < 1 || r.minPasses > (r.runs ?? 1))) err.push(`${at}: minPasses must be an integer 1..runs`);
    if (r.interrupt !== undefined && !(isInt(r.interrupt?.quitAfterMs) && isInt(r.interrupt?.settleMs))) err.push(`${at}: interrupt needs integer quitAfterMs and settleMs`);
    for (const p of phrases) {
      if (typeof p !== "string" || p.trim() === "") err.push(`${at}: empty phrase`);
      else if (Buffer.byteLength(p, "utf8") > MAX_PHRASE_BYTES) err.push(`${at}: phrase over ${MAX_PHRASE_BYTES} bytes`);
      else if (/[\u0000-\u001f]/.test(p)) err.push(`${at}: phrase has a control character`);
    }
    const checks = r.checks ?? [];
    if (!Array.isArray(checks)) err.push(`${at}: checks must be an array`);
    else for (const c of checks) if (![...CDP_CHECKS, ...MAC_CHECKS, ...LOG_CHECKS].includes(c)) err.push(`${at}: unknown check "${c}"`);
    if (r.expect !== undefined && !LOG_EXPECTS.includes(r.expect)) err.push(`${at}: expect must be one of ${LOG_EXPECTS.join("/")}`);
    for (const [pi, p] of perPhrase.entries()) {
      if (typeof p.phrase !== "string" || p.phrase.trim() === "") err.push(`${at}: perPhrase[${pi}] needs a phrase`);
      else if (Buffer.byteLength(p.phrase, "utf8") > MAX_PHRASE_BYTES) err.push(`${at}: perPhrase[${pi}] phrase over ${MAX_PHRASE_BYTES} bytes`);
      if (p.expect === undefined && p.checkParams === undefined) err.push(`${at}: perPhrase[${pi}] needs expect or checkParams`);
      if (p.expect !== undefined && !LOG_EXPECTS.includes(p.expect)) err.push(`${at}: perPhrase[${pi}] expect must be one of ${LOG_EXPECTS.join("/")}`);
    }
    for (const k of Object.keys(r.checkParams ?? {})) if (!checks.includes(k)) err.push(`${at}: checkParams for "${k}" which is not in checks`);
    if (r.maxMs !== undefined && !isInt(r.maxMs)) err.push(`${at}: maxMs must be an integer`);
    // Safety: the rig never injects approvals or secrets.
    const blob = JSON.stringify(r).toLowerCase();
    for (const bad of ["approve", "password", "api_key", "apikey", "secret"]) if (blob.includes(bad)) err.push(`${at}: must not mention "${bad}"`);
  });
  return err;
}

/** Which suite rows are AUTO and which check ids need a file under checks/. */
export function requiredCheckFiles(suite) {
  const ids = new Set();
  for (const r of suite.rows) if (r.tag === "AUTO") for (const c of r.checks ?? []) if (CDP_CHECKS.includes(c)) ids.add(c);
  for (const r of suite.rows) if (r.tag === "AUTO") for (const p of r.perPhrase ?? []) for (const c of Object.keys(p.checkParams ?? {})) if (CDP_CHECKS.includes(c)) ids.add(c);
  return [...ids].sort();
}
