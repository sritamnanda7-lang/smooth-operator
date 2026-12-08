// SPDX-License-Identifier: FSL-1.1-MIT
// Pure helpers for checks/cleanup.mjs delete_saved_event (7a review fixes SF1/SF3): which day to open, which chip is
// ours, and whether the op's params are sane. No browser here, so all of it is unit-tested without a Mac.

const WEEKDAYS = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
const TIME_RE = /^([01]\d|2[0-3]):([0-5]\d)$/;

/**
 * The local date the app saves an event on: a copy of resolve_date in desktop/src-tauri/src/so/exec/ops.rs.
 * dayOffset = today + n; weekday = next occurrence, and the SAME weekday is today only while `time` is still ahead
 * (`today at time <= now` rolls a week). Exactly one of dayOffset / weekday. Null on any bad input.
 * @param {{dayOffset?: number, weekday?: string, time: string}} p
 * @param {Date} now local clock
 */
export function resolveCleanupDate(p, now) {
  const tm = TIME_RE.exec(p?.time ?? "");
  if (!tm || !(now instanceof Date)) return null;
  const hasOff = p.dayOffset !== undefined;
  const hasDay = p.weekday !== undefined;
  if (hasOff === hasDay) return null;
  let ahead;
  if (hasOff) {
    if (!Number.isInteger(p.dayOffset) || p.dayOffset < 0 || p.dayOffset > 400) return null;
    ahead = p.dayOffset;
  } else {
    const want = WEEKDAYS.indexOf(String(p.weekday).toLowerCase());
    if (want < 0) return null;
    const cur = (now.getDay() + 6) % 7; // Monday = 0, as chrono's num_days_from_monday
    ahead = (want + 7 - cur) % 7;
    const at = new Date(now.getFullYear(), now.getMonth(), now.getDate(), Number(tm[1]), Number(tm[2]), 0);
    if (ahead === 0 && at <= now) ahead = 7;
  }
  const d = new Date(now.getFullYear(), now.getMonth(), now.getDate() + ahead);
  return { y: d.getFullYear(), m: d.getMonth() + 1, d: d.getDate() };
}

/** The chip text part IS the title (trimmed, case-sensitive), or starts with `title,` (title and time in one node). */
export function titleMatches(part, title) {
  if (typeof part !== "string" || typeof title !== "string" || title === "") return false;
  const t = part.trim();
  return t === title || t.startsWith(title + ",");
}

/**
 * The chip text shows the event's START time `hhmm` ("15:00") in either display: 24h ("15:00") or 12h ("3pm",
 * "3:00pm", or "3 – 4pm" where the start has no am/pm). Minutes other than :00 are required in 12h too.
 */
export function timeMatches(text, hhmm) {
  const tm = TIME_RE.exec(hhmm ?? "");
  if (!tm || typeof text !== "string") return false;
  // Rebuilt from numbers so no caller text ever reaches a RegExp source (CodeQL js/regex-injection).
  const h = Number(tm[1]);
  const m = Number(tm[2]);
  if (!Number.isInteger(h) || !Number.isInteger(m) || h < 0 || h > 23 || m < 0 || m > 59) return false;
  const min = String(m).padStart(2, "0");
  const h24 = String(h).padStart(2, "0");
  if (new RegExp(`(?<![\\d:])${h24}:${min}(?![\\d])`).test(text)) return true;
  const h12 = h % 12 === 0 ? 12 : h % 12;
  const mer = h < 12 ? "a" : "p";
  const mm = min === "00" ? "(?::00)?" : `:${min}`;
  const withMeridiem = new RegExp(`(?<![\\d:])${h12}${mm}\\s?${mer}\\.?m\\b`, "i");
  const range = new RegExp(`(?<![\\d:])${h12}${mm}\\s*(?:–|—|-|to)\\s*\\d{1,2}(?::\\d\\d)?\\s?[ap]\\.?m\\b`, "i");
  return withMeridiem.test(text) || range.test(text);
}

/** A chip (its visible text parts) is ours only with the exact title AND the expected start time. */
export function chipIsOurs(parts, title, hhmm) {
  if (!Array.isArray(parts)) return false;
  return parts.some((p) => titleMatches(p, title)) && timeMatches(parts.join(" "), hhmm);
}

/**
 * @returns {null | "bad_params" | "not_seen_saved"} null = fine. `savedSeen` must be the literal true: the runner
 * saw `res=24` (Saved) in the app log for this row before it asks for a delete.
 */
export function validateDeleteParams(p, titles, now = new Date()) {
  if (!p || typeof p !== "object") return "bad_params";
  const { y, m, d, title, time } = p;
  if (![y, m, d].every(Number.isInteger)) return "bad_params";
  if (m < 1 || m > 12 || d < 1 || d > 31 || Math.abs(y - now.getFullYear()) > 1) return "bad_params";
  if (!titles.includes(title) || !TIME_RE.test(time ?? "")) return "bad_params";
  return p.savedSeen === true ? null : "not_seen_saved";
}
