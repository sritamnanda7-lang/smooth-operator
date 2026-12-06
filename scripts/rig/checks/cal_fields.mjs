// SPDX-License-Identifier: FSL-1.1-MIT
// F5/F7/V2: the Calendar editor is open and prefilled, and NOT saved. Compares against params; prints booleans only.
import { pagesOn, shotOnFail } from "./_cdp.mjs";

export const id = "cal_fields";

const readFields = () => {
  const title = document.querySelector('input[aria-label="Title"], input[aria-label="Add title"]');
  const times = Array.from(document.querySelectorAll('input[aria-label="Start time"], input[aria-label="End time"]')).map((i) => i.value);
  return { onEditor: /\/eventedit/.test(location.pathname), title: title ? title.value : null, times };
};

/** params: {title: string, startHour24?: number, durationMin?: number (60)}. Titles/times are compared, never returned. */
export async function runCheck({ context }, params = {}) {
  const pages = pagesOn(context, "calendar.google.com", /\/(r\/)?eventedit|\/render/);
  if (pages.length === 0) return { pass: false, code: "no_editor_tab" };
  const f = await pages[0].evaluate(readFields);
  if (!f.onEditor) return { pass: false, code: "not_on_editor" };
  const titleOk = typeof params.title === "string" && f.title === params.title;
  const minutes = (t) => {
    const m = /^(\d{1,2}):(\d{2})\s*(am|pm)?$/i.exec(t ?? "");
    if (!m) return null;
    const h = m[3] ? (Number(m[1]) % 12) + (/pm/i.test(m[3]) ? 12 : 0) : Number(m[1]);
    return h * 60 + Number(m[2]);
  };
  const [s, e] = f.times.map(minutes);
  const startOk = params.startHour24 === undefined || s === params.startHour24 * 60;
  const durOk = s !== null && e !== null && (e - s + 1440) % 1440 === (params.durationMin ?? 60);
  const pass = titleOk && startOk && durOk;
  if (!pass) await shotOnFail(pages[0], "cal_fields");
  return { pass, code: pass ? "prefilled" : "title=" + titleOk + " start=" + startOk + " duration=" + durOk };
}
