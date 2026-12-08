// SPDX-License-Identifier: FSL-1.1-MIT
// Runs one page job at a time (yt_play, docs_open, docs_check, cal_save) and answers with a result code from R.
// Only fixed words and numbers leave this file: never a URL, title or page text. Every browser call is
// raced against the cancel signal, so cancel() ends a job at once even if the browser call never settles.
import { ACTIVE_TAB, AD_WAIT, CAL_SAVE_WAIT, EMPTY_WAIT, CAL_EDIT_RE, DOCS_EDIT_RE, DOCS_URL, LOGIN_CHECKS, PAGE_POLL, PAGE_WAIT, PLAYER_POLL, PLAY_WAIT, RESULTS_WAIT, JOB_MAX, SCAN_POLL, TRY_PLAY, VIDEO_ID_RE, WATCH_WAIT } from "./config.js";
import { SEL, calClick, docsReady, ytPlay, ytPlayer, ytScan } from "./page.js";
import { R } from "./protocol.js";

const HOST = { yt_play: "https://www.youtube.com/*", docs_open: "https://docs.google.com/*", docs_check: "https://docs.google.com/*", cal_save: "https://calendar.google.com/*" };

/** Same origin + path and the one param `key` equal to the expected URL's; other params, %20 vs +, :443, host case are fine. */
function sameUrl(got, want, key) {
  try {
    const g = new URL(got);
    const w = new URL(want);
    return g.origin === w.origin && g.pathname === w.pathname && w.searchParams.get(key) !== null && g.searchParams.get(key) === w.searchParams.get(key);
  } catch {
    return false;
  }
}

/** Thrown to end a job with a result code. */
class Done {
  constructor(r) {
    this.r = r;
  }
}

export function makeTasks({ chrome, ready, now, sleep }) {
  let job = null; // {id, cancel} of the one running job
  let docTab = null; // id of the tab docs_open last found ready; docs_check uses it once

  /**
   * Opens the editor, waits for an enabled Save, clicks it once, then (with guests) clicks Send once in the invitation
   * dialog. One deadline (PAGE_WAIT from the open) covers the editor URL and the enabled Save. The Save injection runs
   * outside call(): a cancel / JOB_MAX that arrives while it is in flight is remembered (sig.r); if the page then
   * clicked, the job goes on to the post-Save phase and ignores it (a half-sent invitation is worse than a late answer),
   * otherwise it ends with that signal and nothing more is injected. After the Save click one deadline covers
   * everything, cancel / JOB_MAX are ignored and any browser error is `timeout` (the event may exist: never "error").
   */
  async function calSave(cmd, open, waitUrl, page, call, nap, sig) {
    const guests = new URL(cmd.url).searchParams.has("add");
    const dl = now() + PAGE_WAIT;
    const tabId = await open(cmd.url, false);
    await waitUrl(tabId, (u) => CAL_EDIT_RE.test(u), PAGE_POLL, Math.max(0, dl - now()));
    let blind = 0;
    let clickAt = 0;
    for (;;) {
      const tab = await call(chrome.tabs.get(tabId));
      blind = tab.status === "complete" && !tab.url ? blind + 1 : 0;
      if (blind >= LOGIN_CHECKS) return R.needs_login;
      if (tab.url && CAL_EDIT_RE.test(tab.url)) {
        if (sig.r) return sig.r;
        if (now() >= dl) return R.timeout;
        clickAt = now();
        let a;
        let hung = false;
        try {
          a = await Promise.race([
            Promise.resolve(chrome.scripting.executeScript({ target: { tabId }, func: calClick, args: [SEL, "save"] })),
            sleep(CAL_SAVE_WAIT + 2000).then(() => {
              hung = true;
            }),
          ]);
        } catch (e) {
          if (sig.r) return sig.r;
          throw e;
        }
        if (!hung && a?.[0]?.result?.s === "clicked") break;
        if (sig.r) return sig.r;
        if (hung) return R.timeout;
      }
      if (now() >= dl) return R.timeout;
      await nap(PAGE_POLL);
    }
    const end = clickAt + CAL_SAVE_WAIT + 2000;
    const late = (p) => Promise.race([p, sleep(Math.max(0, end - now())).then(() => Promise.reject(new Done(R.timeout)))]);
    let sent = !guests;
    try {
      for (;;) {
        const tab = await late(chrome.tabs.get(tabId));
        if (tab.url && !CAL_EDIT_RE.test(tab.url)) return R.saved;
        if (!sent && tab.url && (await late(chrome.scripting.executeScript({ target: { tabId }, func: calClick, args: [SEL, "send"] })))?.[0]?.result?.s === "clicked") sent = true;
        if (now() >= end) return R.timeout;
        await late(sleep(Math.min(PAGE_POLL, end - now())));
      }
    } catch {
      return R.timeout; // any browser error after the Save click: the event may exist, never "error"
    }
  }

  async function exec(cmd, call, sig) {
    if (cmd.op === "docs_open") docTab = null; // a new Doc forgets the old one at once
    const checkTab = cmd.op === "docs_check" ? docTab : null;
    if (cmd.op === "docs_check") docTab = null; // one use, even if the check fails
    // Nothing touches the browser until the storage lockdown succeeded.
    try {
      await call(ready);
    } catch (e) {
      throw e instanceof Done ? e : new Done(R.unsafe);
    }
    if (!(await call(chrome.permissions.contains({ origins: [HOST[cmd.op]] })))) return R.no_access;

    const nap = (ms) => call(sleep(ms));
    const inject = (tabId, func, args) => chrome.scripting.executeScript({ target: { tabId }, func, args });
    const page = async (tabId, func, args) => (await call(inject(tabId, func, args)))?.[0]?.result;

    /** Opens `url` in the foreground (yt_play reuses the YouTube tab used last). Returns the tab id. */
    async function open(url, reuse) {
      const old = reuse ? (await call(chrome.tabs.query({ url: HOST[cmd.op] }))).sort((a, b) => (b.lastAccessed ?? 0) - (a.lastAccessed ?? 0))[0] : undefined;
      const tab = old ? await call(chrome.tabs.update(old.id, { url, active: true })) : await call(chrome.tabs.create({ url, active: ACTIVE_TAB }));
      await call(chrome.windows.update(tab.windowId, { focused: true }).catch(() => {})); // best effort
      return tab.id;
    }

    /** Polls the tab until its URL passes `ok`. Google asking the user to sign in hides the URL: needs_login. */
    async function waitUrl(tabId, ok, poll, limit) {
      const end = now() + limit;
      let blind = 0;
      for (;;) {
        const tab = await call(chrome.tabs.get(tabId));
        if (tab.url && ok(tab.url)) return;
        blind = tab.status === "complete" && !tab.url ? blind + 1 : 0;
        if (blind >= LOGIN_CHECKS) throw new Done(R.needs_login);
        if (now() >= end) throw new Done(R.timeout);
        await nap(poll);
      }
    }

    if (cmd.op === "docs_open") {
      const end = now() + PAGE_WAIT; // one deadline from the open: editor URL and ready
      const tabId = await open(DOCS_URL, false);
      await waitUrl(tabId, (u) => DOCS_EDIT_RE.test(u), PAGE_POLL, Math.max(0, end - now()));
      while ((await page(tabId, docsReady, [SEL])) !== true) {
        if (now() >= end) return R.timeout;
        await nap(PAGE_POLL);
      }
      docTab = tabId;
      return R.editor_open;
    }

    if (cmd.op === "docs_check") {
      if (checkTab === null) return R.not_front;
      let tab;
      try {
        tab = await call(chrome.tabs.get(checkTab));
      } catch (e) {
        if (e instanceof Done) throw e;
        return R.not_front; // the tab is gone
      }
      if (!tab.url || !DOCS_EDIT_RE.test(tab.url) || !tab.active) return R.not_front;
      if ((await call(chrome.windows.get(tab.windowId)))?.focused !== true) return R.not_front;
      return (await page(checkTab, docsReady, [SEL])) === true ? R.editor_open : R.not_front;
    }

    if (cmd.op === "cal_save") return calSave(cmd, open, waitUrl, page, call, nap, sig);

    // yt_play: results page -> first real video -> watch page -> is it playing
    const tabId = await open(cmd.url, true);
    await waitUrl(tabId, (u) => sameUrl(u, cmd.url, "search_query"), SCAN_POLL, PAGE_WAIT); // never scan the old document
    const scanEnd = now() + RESULTS_WAIT;
    let id = null;
    let emptySince = null; // when the results list was first seen empty, in a row
    while (id === null) {
      const r = await page(tabId, ytScan, [SEL, cmd.query]);
      if (r?.s === "consent") return R.consent;
      emptySince = r?.s === "none" ? emptySince ?? now() : null; // a wait or a hit resets it
      if (emptySince !== null && now() - emptySince >= EMPTY_WAIT) return R.no_video;
      if (r?.s === "found") {
        if (typeof r.id !== "string" || !VIDEO_ID_RE.test(r.id)) return R.error; // the page misbehaves: never navigate on its word
        id = r.id;
      } else if (now() >= scanEnd) return R.timeout;
      else await nap(SCAN_POLL);
    }
    const watch = `https://www.youtube.com/watch?v=${id}`;
    await call(chrome.tabs.update(tabId, { url: watch }));
    await waitUrl(tabId, (u) => sameUrl(u, watch, "v"), SCAN_POLL, PAGE_WAIT);

    const start = now();
    let adSince = null;
    let last = "none";
    let prevT = null;
    let tried = false;
    for (;;) {
      const r = await page(tabId, ytPlayer, [SEL, id]);
      last = ["playing", "ad", "paused"].includes(r?.s) ? r.s : "none";
      const t = Number.isFinite(r?.t) ? r.t : 0;
      if (last === "ad" && adSince === null) adSince = now();
      if (last === "playing" && prevT !== null && t > prevT) return R.playing; // the clock must be moving
      prevT = last === "playing" ? t : null;
      if (TRY_PLAY && last === "paused" && !tried && now() - start >= PLAY_WAIT) {
        tried = true;
        inject(tabId, ytPlay, [SEL, id]).catch(() => {}); // fire and forget: play() may never settle
      }
      const end = Math.max(start + WATCH_WAIT, adSince === null ? 0 : adSince + AD_WAIT);
      if (now() >= end) return last === "ad" ? R.ad : last === "paused" ? R.paused : R.timeout;
      await nap(PLAYER_POLL);
    }
  }

  return {
    async run(cmd) {
      if (job) return { r: R.busy, ms: 0 };
      const t0 = now();
      let cancel;
      const cancelled = new Promise((_, rej) => {
        cancel = (r) => rej(new Done(r));
      });
      const sig = { r: null }; // why the job was told to stop (cal_save reads it while its Save click is in flight)
      cancelled.catch((e) => {
        sig.r = e.r;
      });
      const me = { id: cmd.id, cancel: () => cancel(R.cancelled) };
      job = me;
      // Watchdog: whatever a browser call does, a job never outlives JOB_MAX (the app's own deadline is shorter).
      void sleep(JOB_MAX).then(() => {
        if (job === me) cancel(R.timeout);
      });
      let r;
      try {
        r = await exec(cmd, (p) => Promise.race([p, cancelled]), sig);
      } catch (e) {
        r = e instanceof Done ? e.r : R.error; // any browser error: a fixed word, never its message
      } finally {
        job = null;
      }
      return { r, ms: now() - t0 };
    },
    cancel(id) {
      if (job && job.id === id) job.cancel();
    },
    cancelAll() {
      job?.cancel();
    },
  };
}
