// SPDX-License-Identifier: FSL-1.1-MIT
// Step 7a rig: pure verdicts over the app log and the activity file (M3-M6, F9). Text in, booleans and counts out:
// nothing matched is ever returned, so a leak cannot be copied into a report by the check that found it.

/** `{"ts":<unix s>,"ev":n,"task":n,"act":n,"op":n,"res":n}`: the only line shape safety/activity.rs writes. */
export const ACTIVITY_LINE = /^\{"ts":\d{9,11},"ev":\d{1,3},"task":\d{1,10},"act":\d{1,3},"op":\d{1,3},"res":\d{1,3}\}$/;

/** Things that must never be in the log. Names only: the text that matched is never reported. */
export const LEAK_PATTERNS = [
  ["url", /https?:\/\//i],
  ["ext_origin", /chrome-extension:\/\//i],
  ["google_key", /AIza[0-9A-Za-z_-]{10,}/],
  ["sk_key", /\bsk-[A-Za-z0-9_-]{10,}/],
  ["fake_key", /FAKE-KEY/],
  ["key_name", /api[_-]?key|x-goog|authorization|bearer/i],
];

const lines = (text) => String(text ?? "").split("\n").filter((l) => l !== "");

/** Today's activity file: every line has the numbers-only shape, and there is at least one. */
export function activityIntegersOnly(text) {
  const ls = lines(text);
  const bad = ls.filter((l) => !ACTIVITY_LINE.test(l)).length;
  return { pass: ls.length > 0 && bad === 0, code: `lines=${ls.length} bad=${bad}` };
}

/** True when the activity file holds at least one line for each event code in `evs` (e.g. [8] = Stopped). */
export function activityHasEvents(text, evs) {
  const seen = new Set();
  for (const l of lines(text)) {
    const m = /"ev":(\d+)/.exec(l);
    if (m && ACTIVITY_LINE.test(l)) seen.add(Number(m[1]));
  }
  const missing = evs.filter((e) => !seen.has(e));
  return { pass: evs.length > 0 && missing.length === 0, code: `missing=${missing.length}` };
}

/** Raw line count as `wc -l` sees it (blank lines count). */
export function rawLineCount(text) {
  const raw = String(text ?? "").split("\n");
  return raw.length - (raw[raw.length - 1] === "" ? 1 : 0);
}

/**
 * Log lines after `sinceLine` (a `wc -l` count taken before the row ran; 0 = whole log). Slice the RAW lines first, then
 * drop blanks, so the count means the same thing as run.sh logline.
 */
export function logSince(text, sinceLine = 0) {
  return String(text ?? "").split("\n").slice(Math.max(0, sinceLine)).filter((l) => l !== "");
}

/** M6: no leak pattern and none of the literal `sentinels` (the row's own spoken words and fixed draft text). */
export function logIsClean(logLines, sentinels = []) {
  const hits = [];
  for (const [name, re] of LEAK_PATTERNS) if (logLines.some((l) => re.test(l))) hits.push(name);
  for (const s of sentinels) if (typeof s === "string" && s !== "" && logLines.some((l) => l.toLowerCase().includes(s.toLowerCase()))) hits.push("sentinel");
  return { pass: hits.length === 0, code: `hits=${hits.length}${hits.length ? " " + [...new Set(hits)].join(",") : ""}` };
}

/** M3/V4: no brain metrics line (the brain was never called). */
export function noBrainLine(logLines) {
  const n = logLines.filter((l) => /\bbrain outcome=/.test(l)).length;
  return { pass: n === 0, code: `brain_lines=${n}` };
}

/** M2/M4: an `exec outcome=` line with this `res` code (47 = Stopped, 71 = Awaiting, 24 = Saved), and its `ms` if wanted. */
export function execRes(logLines, res) {
  const r = Number(res);
  if (!Number.isInteger(r) || r < 0) return { pass: false, code: "bad_res" };
  const re = new RegExp(`\\bexec outcome=\\d+ op=\\d+ res=${r}\\b`); // numeric only: no caller text in the pattern
  const n = logLines.filter((l) => re.test(l)).length;
  return { pass: n >= 1, code: `res${r}_lines=${n}` };
}

/** Activity file name for a local date, as safety/activity.rs names it. */
export function activityFileName(d = new Date()) {
  const p = (n) => String(n).padStart(2, "0");
  return `activity-${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}.jsonl`;
}

export const LOG_CHECK_IDS = ["activity_integers", "activity_has", "log_clean", "no_brain_line", "exec_res"];

const LOG_ONLY = ["log_clean", "no_brain_line", "exec_res"];

/**
 * Pure dispatch (unit-tested): the texts come in as arguments. `meta` ({ino, size}) is the log file's identity now;
 * params `ino`/`size` are the mark taken with the line count (run.sh logmark). A log that rotated, a mark beyond the
 * end, or an empty slice is INCONCLUSIVE ({pass:false, inconclusive:true}), never a pass.
 */
export function verdict(id, { log = "", activity = "", ino, size }, p = {}) {
  const since = Number.isInteger(p.sinceLine) ? p.sinceLine : 0;
  if (LOG_ONLY.includes(id)) {
    if ((Number.isInteger(p.ino) && Number.isInteger(ino) && p.ino !== ino) || (Number.isInteger(p.size) && Number.isInteger(size) && size < p.size)) {
      return { pass: false, inconclusive: true, code: "rotated" };
    }
    if (since > rawLineCount(log)) return { pass: false, inconclusive: true, code: "since_beyond_end" };
  }
  const ls = logSince(log, since);
  if ((id === "log_clean" || id === "no_brain_line") && ls.length === 0) return { pass: false, inconclusive: true, code: "no_data" };
  switch (id) {
    case "activity_integers": return activityIntegersOnly(activity);
    case "activity_has": return activityHasEvents(activity, Array.isArray(p.evs) ? p.evs.filter(Number.isInteger) : []);
    case "log_clean": return logIsClean(ls, Array.isArray(p.sentinels) ? p.sentinels : []);
    case "no_brain_line": return noBrainLine(ls);
    case "exec_res": return Number.isInteger(p.res) ? execRes(ls, p.res) : { pass: false, code: "bad_params" };
    default: return { pass: false, code: "unknown_check" };
  }
}
