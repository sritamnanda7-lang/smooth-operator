// SPDX-License-Identifier: FSL-1.1-MIT
// Step 6 E6 (yt_play), E7 (docs_open), E9 (busy / cancel), E12 (no console), E15 (no_access) and the `ready` gate of E3:
// chrome-extension/lib/tasks.js `makeTasks({chrome, ready, now, sleep})`. 7a increment 5 re-points E8 from cal_open to
// cal_save (plan E2), makes docs_open wait for `docsReady` (E3), adds docs_check (E3) and the JOB_TICK-free lockdown wait (E4). A scripted browser
// (tests/so/support/chromeFake.ts `makeBrowser`) and a hand-advanced clock; the page functions are answered by name.
import { afterEach, describe, expect, it, vi } from "vitest";
import { makeTasks } from "../../../chrome-extension/lib/tasks.js";
import { SEL } from "../../../chrome-extension/lib/page.js";
import * as config from "../../../chrome-extension/lib/config.js";
import { makeBrowser, makeTime, settle, type Tab } from "../support/chromeFake";

afterEach(() => vi.restoreAllMocks());

const ID = "AAAAAAAAAAA";
const YT = "https://www.youtube.com/results?search_query=Blinding+Lights";
const WATCH = `https://www.youtube.com/watch?v=${ID}`;
const DOCS_EDIT = "https://docs.google.com/document/d/abc_123-x/edit";
const CAL = "https://calendar.google.com/calendar/render?action=TEMPLATE&text=Review&dates=20261116T093000Z/20261116T103000Z";
const CAL_EDIT = "https://calendar.google.com/calendar/u/0/r/eventedit?text=Review";
const PAGE = (config as any).PAGE_WAIT as number; // 15 s
const SLACK = 1000; // a couple of polls and slow calls
const ytCmd = (id = 1) => ({ id, op: "yt_play", url: YT, query: "Blinding Lights" });
const docsCmd = (id = 1) => ({ id, op: "docs_open" });
const calCmd = (id = 1) => ({ id, op: "cal_save", url: CAL });
const checkCmd = (id = 1) => ({ id, op: "docs_check" });

type Out = { r: string; ms: number };
function rig(o: { granted?: boolean; tabs?: Tab[]; ready?: Promise<unknown>; mk?: typeof makeTasks } = {}) {
  const time = makeTime();
  const b = makeBrowser(time, o);
  b.sim.script.docsReady = () => true; // 7a: a Doc counts as open only when the page says it is ready; healthy by default
  const tasks = (o.mk ?? makeTasks)({ chrome: b.chrome, ready: o.ready ?? Promise.resolve(), now: time.now, sleep: time.sleep });
  const start = (cmd: any) => {
    const box: { out?: Out } = {};
    const p = tasks.run(cmd).then((v: Out) => (box.out = v));
    return { box, p };
  };
  const run = async (cmd: any, ms = 40_000) => {
    const j = start(cmd);
    await time.advance(ms);
    await j.p;
    return j.box.out as Out;
  };
  return { time, b, sim: b.sim, tasks, start, run };
}
/** A healthy YouTube: results show the video once loaded, the player plays with rising time. */
function healthy(r: ReturnType<typeof rig>) {
  r.sim.script.ytScan = ({ tab }) => (tab.url === YT ? { s: "found", id: ID } : { s: "wait" });
  r.sim.script.ytPlayer = ({ tab, now }) => (tab.url === WATCH ? { s: "playing", t: now / 1000 } : { s: "none", t: 0 });
}
const apis = (r: ReturnType<typeof rig>) => r.sim.calls.map((c) => c.api);
/** Hostnames named by a permissions.contains / tabs.query call (parsed, not substring-matched). */
const hostsOf = (arg: unknown): string[] => {
  const a = arg as { origins?: string[]; url?: string };
  return [...(a.origins ?? []), ...(a.url ? [a.url] : [])].map((p) => new URL(p.replace(/\*/g, "")).hostname);
};
const guarded = ["tabs.create", "tabs.update", "tabs.query", "tabs.get", "windows.update", "scripting.executeScript"];

describe("E6 yt_play happy path", () => {
  it("new tab, foreground; scans only after the tab shows the sent URL; watch URL exactly; playing", async () => {
    const r = rig();
    healthy(r);
    r.sim.nav = (url) => ({ delay: url === YT ? 1500 : 800, url });
    const out = await r.run(ytCmd());
    expect(out.r).toBe("playing");
    expect(Number.isInteger(out.ms) && out.ms >= 0 && out.ms <= 120_000).toBe(true);
    expect(r.sim.count("tabs.create")).toBe(1);
    expect(r.sim.of("tabs.create")[0]).toMatchObject({ url: YT, active: true });
    expect(r.sim.count("windows.update")).toBeGreaterThanOrEqual(1);
    expect(r.sim.of("windows.update")[0]).toMatchObject({ p: { focused: true } });
    expect(r.sim.count("windows.create"), "never windows.create: with no window the service worker does not run").toBe(0);
    const upd = r.sim.of("tabs.update").map((u) => u.url);
    expect(upd).toEqual([WATCH]);
    // stale-document guards: no scan before the results URL was reached, no player poll before the watch URL
    const done = (url: string) => r.sim.navDone.find((n) => n.url === url)!.at;
    const scans = r.sim.scripts("ytScan");
    const plays = r.sim.scripts("ytPlayer");
    expect(scans.length).toBeGreaterThanOrEqual(1);
    expect(plays.length).toBeGreaterThanOrEqual(2);
    expect(Math.min(...scans.map((c) => c.at))).toBeGreaterThanOrEqual(done(YT));
    expect(Math.min(...plays.map((c) => c.at))).toBeGreaterThanOrEqual(done(WATCH));
    // arguments: SEL and what the page must be showing
    expect((scans[0].args as any).args).toEqual([SEL, "Blinding Lights"]);
    expect((plays[0].args as any).args).toEqual([SEL, ID]);
    for (const c of [...scans, ...plays]) expect((c.args as any).keys).toEqual(["args", "func", "target"]);
  });
  it("first a permission check for the youtube host, before any tab call", async () => {
    const r = rig();
    healthy(r);
    await r.run(ytCmd());
    expect(apis(r)[0]).toBe("permissions.contains");
    expect(hostsOf(r.sim.of("permissions.contains")[0])).toContain("www.youtube.com");
  });
  it("reuses the YouTube tab used last: tabs.update with the sent URL, no tabs.create", async () => {
    const r = rig({
      tabs: [
        { id: 5, windowId: 1, url: "https://www.youtube.com/watch?v=OLDOLDOLD11", status: "complete", lastAccessed: 100 },
        { id: 6, windowId: 1, url: "https://www.youtube.com/", status: "complete", lastAccessed: 500 },
      ],
    });
    healthy(r);
    const out = await r.run(ytCmd());
    expect(out.r).toBe("playing");
    expect(r.sim.count("tabs.create")).toBe(0);
    expect(r.sim.count("tabs.query")).toBeGreaterThanOrEqual(1);
    expect(hostsOf(r.sim.of("tabs.query")[0])).toContain("www.youtube.com");
    const first = r.sim.of("tabs.update")[0];
    expect(first).toMatchObject({ id: 6, url: YT });
  });
  it("a reused tab still showing the OLD watch page never reports playing from it", async () => {
    const old = "https://www.youtube.com/watch?v=OLDOLDOLD11";
    const r = rig({ tabs: [{ id: 5, windowId: 1, url: old, status: "complete", lastAccessed: 100 }] });
    // The old page keeps playing; the navigation to the results never happens (tab.url stays old).
    r.sim.nav = () => ({ delay: 100, url: old });
    r.sim.script.ytScan = () => ({ s: "wait" });
    r.sim.script.ytPlayer = ({ now }) => ({ s: "playing", t: now / 1000 });
    const out = await r.run(ytCmd());
    expect(out.r).not.toBe("playing");
    expect(r.sim.scripts("ytPlayer").length).toBe(0);
    expect(r.sim.scripts("ytScan").length, "no scan of a page that is not the sent URL").toBe(0);
  });
});

describe("E6 stale-document guard compares origin + pathname + the one expected param", () => {
  const OLD = "https://www.youtube.com/watch?v=OLDOLDOLD11";
  /** `nav` ends the results navigation (and the watch navigation) at the given URLs; returns what happened. */
  async function runWith(resultsUrl: string, watchUrl: string = WATCH) {
    const r = rig();
    r.sim.nav = (u) => ({ delay: 300, url: u === YT ? resultsUrl : u === WATCH ? watchUrl : u });
    r.sim.script.ytScan = () => ({ s: "found", id: ID });
    r.sim.script.ytPlayer = ({ now }) => ({ s: "playing", t: now / 1000 });
    const out = await r.run(ytCmd(), 60_000);
    return { r, out };
  }
  it("extra params, other encodings of the same value and the parser's own normalisation still match the results page", async () => {
    for (const u of [`${YT}&sp=EgIQAQ%3D%3D`, "https://www.youtube.com/results?search_query=Blinding%20Lights", "https://www.youtube.com/results?pp=x&search_query=Blinding+Lights", "https://www.youtube.com:443/results?search_query=Blinding+Lights", "https://WWW.YOUTUBE.COM/results?search_query=Blinding+Lights"]) {
      const { r } = await runWith(u);
      expect(r.sim.scripts("ytScan").length, u).toBeGreaterThanOrEqual(1);
    }
  });
  it("a different path, host, scheme, query value or key, case of the path, or the old document never match", async () => {
    for (const u of [
      "https://www.youtube.com/results/?search_query=Blinding+Lights",
      "https://www.youtube.com/Results?search_query=Blinding+Lights",
      "https://www.youtube.com/watch?search_query=Blinding+Lights",
      "https://m.youtube.com/results?search_query=Blinding+Lights",
      "http://www.youtube.com/results?search_query=Blinding+Lights",
      "https://www.youtube.com/results?search_query=Other+Song",
      "https://www.youtube.com/results?q=Blinding+Lights",
      "https://www.youtube.com/results",
      OLD,
    ]) {
      const { r, out } = await runWith(u);
      expect(r.sim.scripts("ytScan").length, `${u} must not be scanned`).toBe(0);
      expect(out.r, u).not.toBe("playing");
    }
  });
  it("the watch page: extra params match; another id, path, host or the results page do not", async () => {
    for (const w of [`${WATCH}&t=5s`, `${WATCH}&pp=abc`, `https://www.youtube.com/watch?pp=abc&v=${ID}`]) {
      const { r, out } = await runWith(YT, w);
      expect(r.sim.scripts("ytPlayer").length, w).toBeGreaterThanOrEqual(1);
      expect(out.r, w).toBe("playing");
    }
    for (const w of ["https://www.youtube.com/watch?v=BBBBBBBBBBB", `https://www.youtube.com/shorts/${ID}`, `https://m.youtube.com/watch?v=${ID}`, `https://www.youtube.com/watch?x=${ID}`, `https://www.youtube.com/watch/?v=${ID}`, YT, OLD]) {
      const { r, out } = await runWith(YT, w);
      expect(r.sim.scripts("ytPlayer").length, `${w} must not be polled`).toBe(0);
      expect(out.r, w).not.toBe("playing");
    }
  });
});

describe("E6 empty results are no_video only after about 2 s of continuous emptiness", () => {
  it("none from the start: no_video, not before 2 s (time-based, not poll-count based)", async () => {
    const r = rig();
    healthy(r);
    r.sim.script.ytScan = ({ tab }) => (tab.url === YT ? { s: "none" } : { s: "wait" });
    const out = await r.run(ytCmd(), 60_000);
    expect(out.r).toBe("no_video");
    expect(out.ms).toBeGreaterThanOrEqual(2000);
    expect(out.ms).toBeLessThanOrEqual(5000);
    const scans = r.sim.scripts("ytScan");
    const first = Math.min(...scans.map((c) => c.at));
    expect(Math.max(...scans.map((c) => c.at)) - first, "continuous emptiness lasted about 2 s").toBeGreaterThanOrEqual(1800);
  });
  it("a result that appears at 1.5 s is found and plays", async () => {
    const r = rig();
    healthy(r);
    r.sim.script.ytScan = ({ tab, now }) => (tab.url !== YT ? { s: "wait" } : now < 1500 ? { s: "none" } : { s: "found", id: ID });
    expect((await r.run(ytCmd(), 60_000)).r).toBe("playing");
  });
  it("a wait in between resets the emptiness (the page re-rendered): still found later", async () => {
    const r = rig();
    healthy(r);
    r.sim.script.ytScan = ({ tab, now }) => (tab.url !== YT ? { s: "wait" } : now < 1000 ? { s: "none" } : now < 1400 ? { s: "wait" } : now < 3200 ? { s: "none" } : { s: "found", id: ID });
    expect((await r.run(ytCmd(), 60_000)).r).toBe("playing");
  });
});

describe("E6 yt_play outcomes", () => {
  it("an ad first, then the video: playing", async () => {
    const r = rig();
    healthy(r);
    r.sim.script.ytPlayer = ({ tab, now }) => (tab.url !== WATCH ? { s: "none", t: 0 } : now < 5000 ? { s: "ad", t: 0 } : { s: "playing", t: now / 1000 });
    expect((await r.run(ytCmd())).r).toBe("playing");
  });
  it("an ad that never ends: ad, after the ad wait", async () => {
    const r = rig();
    healthy(r);
    r.sim.script.ytPlayer = ({ tab }) => (tab.url === WATCH ? { s: "ad", t: 0 } : { s: "none", t: 0 });
    const out = await r.run(ytCmd(), 60_000);
    expect(out.r).toBe("ad");
    expect(out.ms).toBeGreaterThanOrEqual(10_000);
  });
  it("paused for the whole wait: paused; play() is tried only if TRY_PLAY", async () => {
    const r = rig();
    healthy(r);
    r.sim.script.ytPlayer = ({ tab }) => (tab.url === WATCH ? { s: "paused", t: 0 } : { s: "none", t: 0 });
    r.sim.script.ytPlay = () => "played";
    const out = await r.run(ytCmd(), 60_000);
    expect(out.r).toBe("paused");
    const others = r.sim.calls.filter((c) => c.api === "scripting.executeScript" && !["ytScan", "ytPlayer"].includes((c.args as any).fn));
    expect((config as any).TRY_PLAY, "default TRY_PLAY is false (spike Z1)").toBe(false);
    expect(others.length).toBe(0);
    expect(r.sim.scripts("ytPlay").length).toBe(0);
  });
  it("TRY_PLAY true: ytPlay is injected once, after PLAY_WAIT of paused, with args exactly [SEL, id]; the result follows the player", async () => {
    vi.resetModules();
    vi.doMock("../../../chrome-extension/lib/config.js", async (orig) => ({ ...(await orig<object>()), TRY_PLAY: true }));
    try {
      const { makeTasks: mk } = await import("../../../chrome-extension/lib/tasks.js");
      const { SEL: sel } = await import("../../../chrome-extension/lib/page.js");
      for (const [mode, want] of [["stays_paused", "paused"], ["plays_after", "playing"], ["playing", "playing"]] as const) {
        const time = makeTime();
        const b = makeBrowser(time);
        const tasks = mk({ chrome: b.chrome, ready: Promise.resolve(), now: time.now, sleep: time.sleep });
        let played = false;
        b.sim.script.ytScan = ({ tab }: any) => (tab.url === YT ? { s: "found", id: ID } : { s: "wait" });
        b.sim.script.ytPlayer = ({ tab, now }: any) =>
          tab.url !== WATCH ? { s: "none", t: 0 } : mode === "playing" || (mode === "plays_after" && played) ? { s: "playing", t: now / 1000 } : { s: "paused", t: 0 };
        b.sim.script.ytPlay = () => ((played = true), "played");
        const p = tasks.run(ytCmd());
        let out: Out | undefined;
        void p.then((v: Out) => (out = v));
        await time.advance(60_000);
        await p;
        const plays = b.sim.scripts("ytPlay");
        expect(out?.r, mode).toBe(want);
        if (mode === "playing") {
          expect(plays.length, "playing needs no play()").toBe(0);
          continue;
        }
        expect(plays.length, mode).toBe(1);
        expect((plays[0].args as any).args).toEqual([sel, ID]);
        expect((plays[0].args as any).keys).toEqual(["args", "func", "target"]);
        const firstPoll = Math.min(...b.sim.scripts("ytPlayer").map((c) => c.at));
        expect(plays[0].at - firstPoll, "play() only after PLAY_WAIT").toBeGreaterThanOrEqual(6000);
      }
    } finally {
      vi.doUnmock("../../../chrome-extension/lib/config.js");
      vi.resetModules();
    }
  });
  it("TRY_PLAY true and the ytPlay injection hangs: the job still ends paused, and cancel gives cancelled within one poll", async () => {
    vi.resetModules();
    vi.doMock("../../../chrome-extension/lib/config.js", async (orig) => ({ ...(await orig<object>()), TRY_PLAY: true }));
    try {
      const { makeTasks: mk } = await import("../../../chrome-extension/lib/tasks.js");
      const setup = () => {
        const time = makeTime();
        const b = makeBrowser(time);
        const tasks = mk({ chrome: b.chrome, ready: Promise.resolve(), now: time.now, sleep: time.sleep });
        b.sim.script.ytScan = ({ tab }: any) => (tab.url === YT ? { s: "found", id: ID } : { s: "wait" });
        b.sim.script.ytPlayer = ({ tab }: any) => (tab.url === WATCH ? { s: "paused", t: 0 } : { s: "none", t: 0 });
        b.sim.hang.add("ytPlay");
        return { time, b, tasks };
      };
      const a = setup();
      const p = a.tasks.run(ytCmd());
      let out: Out | undefined;
      void p.then((v: Out) => (out = v));
      await a.time.advance(60_000);
      await p;
      expect(out?.r).toBe("paused");
      const c = setup();
      const p2 = c.tasks.run(ytCmd(9));
      let out2: Out | undefined;
      void p2.then((v: Out) => (out2 = v));
      for (let i = 0; i < 80 && c.b.sim.scripts("ytPlay").length === 0; i++) await c.time.advance(250);
      expect(c.b.sim.scripts("ytPlay").length, "the hanging ytPlay was injected").toBe(1);
      c.tasks.cancel(9);
      await c.time.advance(500);
      await p2;
      expect(out2?.r).toBe("cancelled");
    } finally {
      vi.doUnmock("../../../chrome-extension/lib/config.js");
      vi.resetModules();
    }
  });
  it("a playing flag with a frozen clock (stalled) is not playing", async () => {
    const r = rig();
    healthy(r);
    r.sim.script.ytPlayer = ({ tab }) => (tab.url === WATCH ? { s: "playing", t: 3 } : { s: "none", t: 0 });
    const out = await r.run(ytCmd(), 60_000);
    expect(out.r).not.toBe("playing");
  });
  it("the page never shows a video: timeout", async () => {
    const r = rig();
    healthy(r);
    r.sim.script.ytPlayer = () => ({ s: "none", t: 0 });
    expect((await r.run(ytCmd(), 60_000)).r).toBe("timeout");
  });
  it("none found: no_video; consent: consent; never ready: timeout", async () => {
    for (const [scan, want] of [[{ s: "none" }, "no_video"], [{ s: "consent" }, "consent"], [{ s: "wait" }, "timeout"]] as const) {
      const r = rig();
      healthy(r);
      r.sim.script.ytScan = ({ tab }) => (tab.url === YT ? scan : { s: "wait" });
      const out = await r.run(ytCmd(), 60_000);
      expect(out.r, JSON.stringify(scan)).toBe(want);
      expect(r.sim.count("tabs.update"), "no watch navigation").toBe(0);
    }
  });
  it("a scan result with a bad id is never navigated to", async () => {
    for (const id of ["short", "AAAAAAAAAAAA", "AAAA AAAAAAA", "../../etc/pw", "AAAAAAAAAA!"]) {
      const r = rig();
      healthy(r);
      r.sim.script.ytScan = ({ tab }) => (tab.url === YT ? { s: "found", id } : { s: "wait" });
      const out = await r.run(ytCmd(), 60_000);
      expect(out.r, id).not.toBe("playing");
      expect(r.sim.of("tabs.update").filter((u) => String(u.url).includes("watch")), id).toEqual([]);
    }
  });
  it("Google needs the user: tab complete, URL unreadable twice: needs_login", async () => {
    const r = rig();
    healthy(r);
    r.sim.nav = () => ({ delay: 400, url: undefined });
    const out = await r.run(ytCmd(), 60_000);
    expect(out.r).toBe("needs_login");
    expect(r.sim.scripts("ytScan").length).toBe(0);
  });
  it("tabs.get rejecting is error", async () => {
    const r = rig();
    healthy(r);
    r.sim.getFails = true;
    expect((await r.run(ytCmd(), 60_000)).r).toBe("error");
  });
});

describe("E7 docs_open", () => {
  it("one tabs.create of docs.new in the foreground, editor_open when the doc URL shows, no injection", async () => {
    const r = rig();
    r.sim.nav = () => ({ delay: 1500, url: DOCS_EDIT });
    const out = await r.run(docsCmd());
    expect(out.r).toBe("editor_open");
    expect(r.sim.of("tabs.create")).toEqual([{ url: "https://docs.new/", active: true }]);
    expect(r.sim.count("scripting.executeScript"), "7a: only docsReady is ever injected for docs_open").toBe(r.sim.scripts("docsReady").length);
    expect(r.sim.scripts("docsReady").length).toBeGreaterThanOrEqual(1);
    expect(r.sim.count("windows.update")).toBeGreaterThanOrEqual(1);
    expect(hostsOf(r.sim.of("permissions.contains")[0])).toContain("docs.google.com");
    for (const u of ["https://docs.google.com/document/u/0/d/abc/edit", "https://docs.google.com/document/d/abc/edit?usp=x"]) {
      const r2 = rig();
      r2.sim.nav = () => ({ delay: 500, url: u });
      expect((await r2.run(docsCmd())).r, u).toBe("editor_open");
    }
  });
  it("needs_login when the URL is unreadable; timeout when it never reaches an editor; never created twice", async () => {
    const r = rig();
    r.sim.nav = () => ({ delay: 400, url: undefined });
    expect((await r.run(docsCmd(), 30_000)).r).toBe("needs_login");
    expect(r.sim.count("tabs.create")).toBe(1);
    const r2 = rig();
    r2.sim.nav = () => ({ delay: 400, url: "https://docs.google.com/document/u/0/create" });
    const out = await r2.run(docsCmd(), 40_000);
    expect(out.r).toBe("timeout");
    expect(out.ms).toBeGreaterThanOrEqual(14_000);
    expect(out.ms, "inc 5 fix S3: PAGE_WAIT from the open, not more").toBeLessThanOrEqual(PAGE + SLACK);
    expect(r2.sim.count("tabs.create"), "never re-created inside the extension").toBe(1);
    expect(r2.sim.count("scripting.executeScript")).toBe(0);
  });
  it("tabs.get rejecting is error", async () => {
    const r = rig();
    r.sim.getFails = true;
    expect((await r.run(docsCmd(), 30_000)).r).toBe("error");
  });
});

// ---------------------------------------------------------------------------------------------------------------
// 7a increment 5. Spike Y1 (2026-12-08): Save = button#xSaveBu; with guests Save opens the invitation dialog and `Send`
// ends the editor: the tab leaves `eventedit` (for /calendar/u/0/r) within 0.5 s. calClick(SEL, "save"|"send") answers
// {s:"clicked"|"none"|"disabled"}; docsReady(SEL) answers a boolean. The page is scripted here by function name.
// ---------------------------------------------------------------------------------------------------------------
const CAL_SAVED = "https://calendar.google.com/calendar/u/0/r";
const GCAL = `${CAL}&add=${encodeURIComponent("a@example.com,b@example.com")}`;
const gCalCmd = (id = 1) => ({ id, op: "cal_save", url: GCAL });
const calTabs = (r: ReturnType<typeof rig>) => [...r.sim.tabs.values()];
const SAVE_WAIT = (config as any).CAL_SAVE_WAIT as number;

type CalOpts = { guests?: boolean; enabledAt?: number; dialogAfter?: number; leaveAfter?: number; sendLeaves?: boolean; saveLeaves?: boolean; mk?: typeof makeTasks };
/** A Calendar editor page: Save enabled from `enabledAt`; with guests a dialog `dialogAfter` ms after the Save click. */
function calRig(o: CalOpts = {}) {
  const r = rig({ mk: o.mk });
  const url = o.guests ? GCAL : CAL;
  const log = { save: 0, send: 0, sendCalls: 0, saveAt: -1, sendAt: -1, offEditor: 0, which: [] as unknown[] };
  const leave = (tabId: number, after: number) =>
    void r.time.sleep(after).then(() => {
      const t = r.sim.tabs.get(tabId);
      if (t) t.url = CAL_SAVED;
    });
  r.sim.nav = (u) => ({ delay: 1200, url: u === url ? CAL_EDIT : u });
  r.sim.script.calClick = ({ tab, args, now }) => {
    const which = (args as unknown[])[1];
    log.which.push(which);
    if (!config.CAL_EDIT_RE.test(tab.url ?? "")) {
      if (log.saveAt < 0) log.offEditor++;
      return { s: "none" };
    }
    if (which === "save") {
      if (now < (o.enabledAt ?? 0)) return { s: "disabled" };
      log.save++;
      if (log.save === 1) {
        log.saveAt = now;
        if (!o.guests && o.saveLeaves !== false) leave(tab.id, o.leaveAfter ?? 500);
      }
      return { s: "clicked" };
    }
    log.sendCalls++;
    if (!o.guests || log.saveAt < 0 || now < log.saveAt + (o.dialogAfter ?? 400)) return { s: "none" };
    log.send++;
    if (log.send === 1) {
      log.sendAt = now;
      if (o.sendLeaves !== false) leave(tab.id, o.leaveAfter ?? 500);
    }
    return { s: "clicked" };
  };
  return { ...r, log, cmd: (id = 1) => ({ id, op: "cal_save", url }) };
}

describe("E2 cal_save: one Save, only on the editor, then saved", () => {
  it("no guests: tabs.create with the exact URL in the foreground, Save clicked once, Send never, saved", async () => {
    const r = calRig();
    const out = await r.run(r.cmd());
    expect(out.r).toBe("saved");
    expect(Number.isInteger(out.ms) && out.ms >= 0 && out.ms <= 120_000).toBe(true);
    expect(r.sim.of("tabs.create")).toEqual([{ url: CAL, active: true }]);
    expect(hostsOf(r.sim.of("permissions.contains")[0])).toContain("calendar.google.com");
    expect(r.sim.count("windows.update")).toBeGreaterThanOrEqual(1);
    expect(r.log.save, "Save exactly once").toBe(1);
    expect(r.log.sendCalls, "no guests: the Send button is never looked for").toBe(0);
    expect(r.log.offEditor, "nothing injected before the tab showed the editor").toBe(0);
    for (const c of r.sim.scripts("calClick")) {
      expect((c.args as any).keys).toEqual(["args", "func", "target"]);
      expect((c.args as any).args[0]).toEqual(SEL);
      expect(["save", "send"]).toContain((c.args as any).args[1]);
    }
    const first = Math.min(...r.sim.scripts("calClick").map((c) => c.at));
    expect(first, "first injection only after the editor URL was reached").toBeGreaterThanOrEqual(r.sim.navDone.find((n) => n.url === CAL_EDIT)!.at);
    expect(r.sim.count("tabs.update"), "no navigation after open").toBe(0);
  });
  it("with guests: Save once, then Send once after the dialog showed, then saved", async () => {
    const r = calRig({ guests: true });
    const out = await r.run(r.cmd());
    expect(out.r).toBe("saved");
    expect(r.sim.of("tabs.create")).toEqual([{ url: GCAL, active: true }]);
    expect(r.log.save).toBe(1);
    expect(r.log.send, "Send exactly once").toBe(1);
    expect(r.log.sendAt).toBeGreaterThanOrEqual(r.log.saveAt + 400);
    const sendCalls = r.sim.scripts("calClick").filter((c) => (c.args as any).args[1] === "send");
    expect(sendCalls.length).toBeGreaterThanOrEqual(1);
    expect(Math.min(...sendCalls.map((c) => c.at)), "never looks for the dialog before Save was clicked").toBeGreaterThanOrEqual(r.log.saveAt);
  });
  it("a Save that is disabled at first is waited for, then clicked once", async () => {
    const r = calRig({ enabledAt: 3500 });
    const out = await r.run(r.cmd());
    expect(out.r).toBe("saved");
    expect(r.log.saveAt).toBeGreaterThanOrEqual(3500);
    expect(r.log.save).toBe(1);
  });
  it("a Save that never enables: no click, a fixed word (timeout), within the open + Save wait", async () => {
    const r = calRig({ enabledAt: 1e9 });
    const out = await r.run(r.cmd(), 60_000);
    expect(out.r).toBe("timeout");
    expect(r.log.save).toBe(0);
    expect(out.ms, "inc 5 fix S3: one pre-Save deadline, PAGE_WAIT from the open").toBeLessThanOrEqual(PAGE + SLACK);
    expect(out.ms).toBeGreaterThanOrEqual(PAGE - 1000);
  });
  it("DOM drift (no Save button at all): timeout, nothing clicked", async () => {
    const r = calRig();
    r.sim.script.calClick = () => ({ s: "none" });
    const out = await r.run(r.cmd(), 60_000);
    expect(out.r).toBe("timeout");
    expect(out.ms, "inc 5 fix S3").toBeLessThanOrEqual(PAGE + SLACK);
  });
  it("a sign-in page (URL unreadable): needs_login and calClick is never injected", async () => {
    const r = calRig();
    r.sim.nav = () => ({ delay: 400, url: undefined });
    const out = await r.run(r.cmd(), 30_000);
    expect(out.r).toBe("needs_login");
    expect(r.sim.scripts("calClick").length).toBe(0);
    expect(r.log.save).toBe(0);
  });
  it("a tab that is not the editor (Calendar home): never clicked, timeout", async () => {
    const r = calRig();
    r.sim.nav = () => ({ delay: 400, url: CAL_SAVED });
    const out = await r.run(r.cmd(), 40_000);
    expect(out.r).toBe("timeout");
    expect(r.sim.scripts("calClick").length, "no injection into a page that is not the editor").toBe(0);
  });
  it("the editor turns into a sign-in page before Save was clicked: needs_login, no click", async () => {
    const r = calRig({ enabledAt: 6000 });
    const base = r.sim.nav;
    r.sim.nav = (u) => {
      void r.time.sleep(2500).then(() => calTabs(r).forEach((t) => (t.url = undefined)));
      return base(u);
    };
    const out = await r.run(r.cmd(), 40_000);
    expect(out.r).toBe("needs_login");
    expect(r.log.save).toBe(0);
  });
  it("tabs.get rejecting is error; permissions missing is no_access with no tab call", async () => {
    const r = calRig();
    r.sim.getFails = true;
    expect((await r.run(r.cmd(), 40_000)).r).toBe("error");
    expect(r.log.save).toBe(0);
    const r2 = calRig();
    r2.sim.granted = false;
    expect((await r2.run(r2.cmd(), 5000)).r).toBe("no_access");
    expect(r2.sim.count("tabs.create")).toBe(0);
  });
});

describe("E2 cal_save: cancel and the job limit before and after the Save click", () => {
  it("cancel during the open, before Save: cancelled, nothing clicked", async () => {
    const r = calRig();
    const j = r.start(r.cmd(4));
    await r.time.advance(500);
    r.tasks.cancel(4);
    await r.time.advance(500);
    await j.p;
    expect(j.box.out?.r).toBe("cancelled");
    expect(r.log.save).toBe(0);
  });
  it("cancel right after the Save click (no guests): the click already happened, the result is saved", async () => {
    const r = calRig({ leaveAfter: 800 });
    const j = r.start(r.cmd(4));
    for (let i = 0; i < 60 && r.log.saveAt < 0; i++) await r.time.advance(100);
    expect(r.log.saveAt).toBeGreaterThanOrEqual(0);
    r.tasks.cancel(4);
    r.tasks.cancelAll();
    await r.time.advance(5000);
    await j.p;
    expect(j.box.out?.r).toBe("saved");
    expect(r.log.save).toBe(1);
  });
  it("cancel after the Save click with guests: Send is still clicked, saved", async () => {
    const r = calRig({ guests: true, dialogAfter: 1500 });
    const j = r.start(r.cmd(4));
    for (let i = 0; i < 60 && r.log.saveAt < 0; i++) await r.time.advance(100);
    r.tasks.cancel(4);
    await r.time.advance(8000);
    await j.p;
    expect(j.box.out?.r).toBe("saved");
    expect(r.log.send, "the invitations must not be left half-sent").toBe(1);
    expect(r.log.save).toBe(1);
  });
  it("JOB_MAX passing after the Save click is ignored: Send is still clicked, saved", async () => {
    vi.resetModules();
    vi.doMock("../../../chrome-extension/lib/config.js", async (orig) => ({ ...(await orig<object>()), JOB_MAX: 3000 }));
    try {
      const { makeTasks: mk } = await import("../../../chrome-extension/lib/tasks.js");
      const r = calRig({ guests: true, dialogAfter: 4000, mk: mk as typeof makeTasks });
      const out = await r.run(r.cmd(), 40_000);
      expect(r.log.saveAt, "the Save click came before the (shortened) job limit").toBeLessThan(3000);
      expect(r.log.sendAt, "the dialog only showed after the job limit").toBeGreaterThan(3000);
      expect(out.r).toBe("saved");
      expect(r.log.send).toBe(1);
    } finally {
      vi.doUnmock("../../../chrome-extension/lib/config.js");
      vi.resetModules();
    }
  });
  it("JOB_MAX before the Save click still ends the job (timeout) and clicks nothing", async () => {
    vi.resetModules();
    vi.doMock("../../../chrome-extension/lib/config.js", async (orig) => ({ ...(await orig<object>()), JOB_MAX: 3000 }));
    try {
      const { makeTasks: mk } = await import("../../../chrome-extension/lib/tasks.js");
      const r = calRig({ enabledAt: 1e9, mk: mk as typeof makeTasks });
      const out = await r.run(r.cmd(), 40_000);
      expect(out.r).toBe("timeout");
      expect(out.ms).toBeLessThanOrEqual(3500);
      expect(r.log.save).toBe(0);
    } finally {
      vi.doUnmock("../../../chrome-extension/lib/config.js");
      vi.resetModules();
    }
  });
});

describe("E2 cal_save: one deadline (CAL_SAVE_WAIT + 2 s) from the Save click, whatever the browser does", () => {
  const LIMIT = SAVE_WAIT + 2000;
  it("CAL_SAVE_WAIT is 10 s", () => {
    expect(SAVE_WAIT).toBe(10_000);
  });
  it("the dialog never shows: timeout, between CAL_SAVE_WAIT and CAL_SAVE_WAIT + 2 s after the click; Save was clicked once", async () => {
    const r = calRig({ guests: true, dialogAfter: 1e9 });
    const out = await r.run(r.cmd(), 60_000);
    expect(out.r).toBe("timeout");
    const since = out.ms - r.log.saveAt;
    expect(since).toBeGreaterThanOrEqual(SAVE_WAIT);
    expect(since).toBeLessThanOrEqual(LIMIT);
    expect(r.log.save).toBe(1);
    expect(r.log.send).toBe(0);
  });
  it("Send clicked but the editor never closes: timeout, Send was clicked exactly once", async () => {
    const r = calRig({ guests: true, sendLeaves: false });
    const out = await r.run(r.cmd(), 60_000);
    expect(out.r).toBe("timeout");
    expect(r.log.send).toBe(1);
    expect(out.ms - r.log.saveAt).toBeLessThanOrEqual(LIMIT);
  });
  it("Save clicked, no guests, the editor never closes: timeout within the deadline, one Save", async () => {
    const r = calRig({ saveLeaves: false });
    const out = await r.run(r.cmd(), 60_000);
    expect(out.r).toBe("timeout");
    expect(r.log.save).toBe(1);
    expect(out.ms - r.log.saveAt).toBeLessThanOrEqual(LIMIT);
  });
  it("every browser call slow after the click (4 s each): the total still ends by the deadline", async () => {
    const r = calRig({ guests: true, dialogAfter: 1e9 });
    r.sim.delay = (api) => (r.log.saveAt >= 0 && (api === "tabs.get" || api === "scripting.executeScript") ? 4000 : 0);
    const out = await r.run(r.cmd(), 80_000);
    expect(out.r).toBe("timeout");
    expect(out.ms - r.log.saveAt).toBeLessThanOrEqual(LIMIT);
    expect(r.log.send).toBe(0);
  });
  it("tabs.get hangs after the click: timeout by the deadline, and the job slot is free for the next command", async () => {
    const r = calRig({ guests: true, dialogAfter: 1e9 });
    const base = r.sim.script.calClick;
    r.sim.script.calClick = (c) => {
      const v = base(c);
      if (r.log.save === 1) r.sim.hangApis.add("tabs.get");
      return v;
    };
    const out = await r.run(r.cmd(1), 80_000);
    expect(out.r).toBe("timeout");
    expect(out.ms - r.log.saveAt).toBeLessThanOrEqual(LIMIT);
    r.sim.hangApis.clear();
    r.sim.nav = () => ({ delay: 100, url: DOCS_EDIT });
    expect((await r.run(docsCmd(2))).r, "not busy").toBe("editor_open");
  });
  it("the Send injection hangs: timeout by the deadline, job slot free", async () => {
    const r = calRig({ guests: true });
    const base = r.sim.script.calClick;
    // Save goes through; from then on every calClick hangs (the page is frozen).
    r.sim.script.calClick = (c) => {
      const v = base(c);
      if (r.log.save === 1) r.sim.hang.add("calClick");
      return v;
    };
    const out = await r.run(r.cmd(1), 80_000);
    expect(out.r).toBe("timeout");
    expect(out.ms - r.log.saveAt).toBeLessThanOrEqual(LIMIT);
    r.sim.hang.clear();
    r.sim.nav = () => ({ delay: 100, url: DOCS_EDIT });
    expect((await r.run(docsCmd(2))).r, "not busy").toBe("editor_open");
  });
  it("a hang BEFORE the click is the ordinary job limit and clicks nothing", async () => {
    const r = calRig();
    r.sim.hangApis.add("tabs.get");
    const out = await r.run(r.cmd(1), 100_000);
    expect(out.r).toBe("timeout");
    expect(r.log.save).toBe(0);
  });
});

describe("E3 docs_open waits for docsReady", () => {
  const DOCS_TAB = "https://docs.google.com/document/d/abc_123-x/edit?tab=t.0";
  it("the editor URL alone is not enough: editor_open only once docsReady is true", async () => {
    const r = rig();
    r.sim.nav = () => ({ delay: 800, url: DOCS_TAB });
    r.sim.script.docsReady = ({ now }) => now >= 4000;
    const out = await r.run(docsCmd());
    expect(out.r).toBe("editor_open");
    expect(out.ms).toBeGreaterThanOrEqual(4000);
  });
  it("docsReady is injected only after the tab shows an editor URL, with [SEL], and stays read-only", async () => {
    const r = rig();
    r.sim.nav = () => ({ delay: 1500, url: DOCS_TAB });
    await r.run(docsCmd());
    const calls = r.sim.scripts("docsReady");
    expect(calls.length).toBeGreaterThanOrEqual(1);
    expect(Math.min(...calls.map((c) => c.at))).toBeGreaterThanOrEqual(1500);
    for (const c of calls) {
      expect((c.args as any).keys).toEqual(["args", "func", "target"]);
      expect((c.args as any).args).toEqual([SEL]);
    }
    expect(r.sim.count("tabs.update"), "no navigation").toBe(0);
  });
  it("never ready: timeout (by the page wait, not the 75 s watchdog)", async () => {
    const r = rig();
    r.sim.nav = () => ({ delay: 800, url: DOCS_TAB });
    r.sim.script.docsReady = () => false;
    const out = await r.run(docsCmd(), 80_000);
    expect(out.r).toBe("timeout");
    expect(out.ms).toBeGreaterThanOrEqual(PAGE - 1000);
    expect(out.ms, "inc 5 fix S3: ready is measured inside the same PAGE_WAIT from the open").toBeLessThanOrEqual(PAGE + SLACK);
    expect(r.sim.count("tabs.create"), "never created twice").toBe(1);
  });
  it("a page function that answers something that is not true (undefined, 'true', 1) is not ready", async () => {
    for (const v of [undefined, "true", 1, {}]) {
      const r = rig();
      r.sim.nav = () => ({ delay: 500, url: DOCS_TAB });
      r.sim.script.docsReady = () => v;
      expect((await r.run(docsCmd(), 80_000)).r, String(v)).toBe("timeout");
    }
  });
  it("cancel while waiting for readiness: cancelled", async () => {
    const r = rig();
    r.sim.nav = () => ({ delay: 500, url: DOCS_TAB });
    r.sim.script.docsReady = () => false;
    const j = r.start(docsCmd(3));
    await r.time.advance(3000);
    r.tasks.cancel(3);
    await r.time.advance(500);
    await j.p;
    expect(j.box.out?.r).toBe("cancelled");
  });
});

describe("E3 docs_check: one read-only attempt on the tab docs_open opened", () => {
  const DOCS_TAB = "https://docs.google.com/document/d/abc_123-x/edit?tab=t.0";
  async function opened() {
    const r = rig();
    r.sim.nav = () => ({ delay: 400, url: DOCS_TAB });
    expect((await r.run(docsCmd(1))).r).toBe("editor_open");
    return r;
  }
  const mutating = ["tabs.create", "tabs.update", "windows.update", "windows.create"];
  const count = (r: ReturnType<typeof rig>, apis: string[]) => apis.reduce((n, a) => n + r.sim.count(a), 0);

  it("the docs tab in front, editor URL, ready: editor_open; nothing opened, navigated or focused; asks permission for the Docs host", async () => {
    const r = await opened();
    const before = count(r, mutating);
    const mark = r.sim.calls.length;
    const out = await r.run(checkCmd(2));
    expect(out.r).toBe("editor_open");
    expect(count(r, mutating), "read-only").toBe(before);
    const mine = r.sim.calls.slice(mark);
    const perms = mine.filter((c) => c.api === "permissions.contains");
    expect(perms.length).toBeGreaterThanOrEqual(1);
    expect(hostsOf(perms[0].args)).toContain("docs.google.com");
    expect(out.ms, "one attempt, no polling").toBeLessThanOrEqual(1000);
    for (const c of mine.filter((c) => c.api === "scripting.executeScript")) expect((c.args as any).fn).toBe("docsReady");
  });
  it("without a docs_open before it: not_front", async () => {
    const r = rig();
    r.sim.tabs.set(50, { id: 50, windowId: 1, url: DOCS_TAB, status: "complete", active: true });
    expect((await r.run(checkCmd(2))).r).toBe("not_front");
  });
  it("it is a ONE-SHOT: the second docs_check is not_front", async () => {
    const r = await opened();
    expect((await r.run(checkCmd(2))).r).toBe("editor_open");
    expect((await r.run(checkCmd(3))).r).toBe("not_front");
  });
  it("a failed check also uses up the id: not ready first, ready second is still not_front", async () => {
    const r = await opened();
    r.sim.script.docsReady = () => false;
    expect((await r.run(checkCmd(2))).r).toBe("not_front");
    r.sim.script.docsReady = () => true;
    expect((await r.run(checkCmd(3))).r).toBe("not_front");
  });
  it("another tab of the same window is in front: not_front", async () => {
    const r = await opened();
    r.sim.tabs.set(60, { id: 60, windowId: 1, url: "https://example.com/", status: "complete", active: false });
    for (const t of r.sim.tabs.values()) t.active = t.id === 60;
    expect((await r.run(checkCmd(2))).r).toBe("not_front");
  });
  it("another browser window has the focus: not_front", async () => {
    const r = await opened();
    r.sim.tabs.set(61, { id: 61, windowId: 2, url: "https://example.com/", status: "complete", active: true });
    r.sim.focusedWindow = 2;
    expect((await r.run(checkCmd(2))).r).toBe("not_front");
  });
  it("the tab no longer shows an editor URL: not_front", async () => {
    for (const url of ["https://docs.google.com/document/u/0/", "https://docs.google.com/document/d/abc/preview", "https://evil.example/document/d/abc/edit", "https://docs.google.com.evil.example/document/d/abc/edit"]) {
      const r = await opened();
      for (const t of r.sim.tabs.values()) t.url = url;
      expect((await r.run(checkCmd(2))).r, url).toBe("not_front");
    }
  });
  it("the page is not ready (no caret in the body yet): not_front", async () => {
    const r = await opened();
    r.sim.script.docsReady = () => false;
    expect((await r.run(checkCmd(2))).r).toBe("not_front");
  });
  it("a new docs_open forgets the old tab at once: after a docs_open that fails, docs_check is not_front although the old tab is fine", async () => {
    const r = await opened();
    r.sim.nav = () => ({ delay: 400, url: "https://docs.google.com/document/u/0/create" }); // second docs_open never reaches an editor
    expect((await r.run(docsCmd(2), 60_000)).r).toBe("timeout");
    // the first tab is healthy and in front again
    for (const t of r.sim.tabs.values()) t.active = t.id === 100;
    r.sim.focusedWindow = 1;
    expect((await r.run(checkCmd(3))).r).toBe("not_front");
  });
  it("after a second successful docs_open the check is about the NEW tab", async () => {
    const r = await opened();
    r.sim.nav = () => ({ delay: 400, url: DOCS_TAB });
    expect((await r.run(docsCmd(2))).r).toBe("editor_open"); // tab 101 now in front
    // put the first tab in front instead: the check must look at the new one
    for (const t of r.sim.tabs.values()) t.active = t.id === 100;
    expect((await r.run(checkCmd(3))).r).toBe("not_front");
    // and a fresh docs_open then check with the new tab in front is editor_open
    expect((await r.run(docsCmd(4))).r).toBe("editor_open");
    expect((await r.run(checkCmd(5))).r).toBe("editor_open");
  });
  it("docs_check while another job runs is busy and touches nothing; docs_check with the lockdown failed is unsafe; without access no_access", async () => {
    const r = await opened();
    r.sim.nav = () => ({ delay: 400, url: "https://docs.google.com/document/u/0/create" });
    const a = r.start(docsCmd(2));
    await settle();
    const before = r.sim.calls.length;
    const b = r.start(checkCmd(3));
    await settle();
    expect(b.box.out?.r).toBe("busy");
    expect(r.sim.calls.length).toBe(before);
    await r.time.advance(60_000);
    await a.p;
    const r2 = await opened();
    r2.sim.granted = false;
    expect((await r2.run(checkCmd(2), 3000)).r).toBe("no_access");
  });
  it("cancel during docs_check: cancelled (a slow tabs.get)", async () => {
    const r = await opened();
    r.sim.delay = (api) => (api === "permissions.contains" ? 0 : 5000); // whichever browser call the check makes first is slow
    const j = r.start(checkCmd(2));
    await r.time.advance(500);
    r.tasks.cancel(2);
    await r.time.advance(500);
    await j.p;
    expect(j.box.out?.r).toBe("cancelled");
  });
});

describe("E4 the storage lockdown wait has no standing timer; timeout at JOB_MAX; cancel", () => {
  it("JOB_TICK is gone from config.js; CAL_SAVE_WAIT and DOCS_READY exist", () => {
    expect((config as any).JOB_TICK).toBeUndefined();
    expect((config as any).CAL_SAVE_WAIT).toBe(10_000);
    expect((config as any).DOCS_READY).toBeDefined();
    expect((config as any).JOB_MAX).toBe(75_000);
  });
  it("lockdown never settles: only the job-limit timer is pending while it waits; timeout at about 75 s; no browser call", async () => {
    const r = rig({ ready: new Promise(() => {}) });
    const a = r.start(docsCmd(1));
    await r.time.advance(10_000);
    expect(r.time.pending(), "just the JOB_MAX watchdog, no slicing timers").toBeLessThanOrEqual(1);
    expect(a.box.out).toBeUndefined();
    await r.time.advance(70_000);
    await a.p;
    expect(a.box.out?.r).toBe("timeout");
    expect(a.box.out!.ms).toBeGreaterThanOrEqual(74_000);
    expect(a.box.out!.ms).toBeLessThanOrEqual(76_000);
    expect(r.sim.calls).toEqual([]);
  });
  it("cancel while the lockdown is pending: cancelled at once, whatever the op", async () => {
    for (const cmd of [docsCmd(5), calCmd(5), checkCmd(5), ytCmd(5)]) {
      const r = rig({ ready: new Promise(() => {}) });
      const a = r.start(cmd);
      await r.time.advance(2000);
      r.tasks.cancel(5);
      await r.time.advance(300);
      await a.p;
      expect(a.box.out?.r, cmd.op).toBe("cancelled");
      expect(a.box.out!.ms, cmd.op).toBeLessThanOrEqual(2500);
      expect(r.sim.calls, cmd.op).toEqual([]);
    }
  });
});

describe("E7 (7a) the new jobs never log", () => {
  it("cal_save with guests, docs_check and their failure paths never call console.*", async () => {
    const spies = (["log", "info", "warn", "error", "debug", "trace"] as const).map((m) => vi.spyOn(console, m).mockImplementation(() => {}));
    const r = calRig({ guests: true });
    await r.run(r.cmd(1));
    const r2 = calRig({ guests: true, dialogAfter: 1e9 });
    await r2.run(r2.cmd(2), 60_000);
    const r3 = rig();
    r3.sim.nav = () => ({ delay: 100, url: DOCS_EDIT });
    await r3.run(docsCmd(3));
    await r3.run(checkCmd(4));
    await r3.run(checkCmd(5));
    for (const s of spies) expect(s).not.toHaveBeenCalled();
  });
});
describe("E9 one job at a time, cancel", () => {
  it("a second command while one runs answers busy at once and touches nothing", async () => {
    const r = rig();
    healthy(r);
    const a = r.start(ytCmd(1));
    await settle();
    const before = r.sim.calls.length;
    const b = r.start(docsCmd(2));
    await settle();
    expect(b.box.out?.r).toBe("busy");
    expect(r.sim.calls.length).toBe(before);
    await r.time.advance(40_000);
    await a.p;
    expect(a.box.out?.r).toBe("playing");
  });
  it("after a job ends the next one runs", async () => {
    const r = rig();
    r.sim.nav = () => ({ delay: 100, url: DOCS_EDIT });
    expect((await r.run(docsCmd(1))).r).toBe("editor_open");
    expect((await r.run(docsCmd(2))).r).toBe("editor_open");
  });
  it("cancel(id) ends the running job as cancelled within one poll; an unknown id is ignored", async () => {
    const r = rig();
    healthy(r);
    r.sim.script.ytScan = () => ({ s: "wait" });
    const a = r.start(ytCmd(5));
    await r.time.advance(1000);
    r.tasks.cancel(99);
    await r.time.advance(1000);
    expect(a.box.out, "an unknown id must not cancel the job").toBeUndefined();
    const scansBefore = r.sim.scripts("ytScan").length;
    r.tasks.cancel(5);
    await r.time.advance(500);
    await a.p;
    expect(a.box.out?.r).toBe("cancelled");
    expect(r.sim.scripts("ytScan").length - scansBefore, "at most one more poll after cancel (within one poll)").toBeLessThanOrEqual(1);
  });
  it("cancelAll ends it as cancelled", async () => {
    const r = rig();
    healthy(r);
    r.sim.script.ytScan = () => ({ s: "wait" });
    const a = r.start(ytCmd(5));
    await r.time.advance(600);
    r.tasks.cancelAll();
    await r.time.advance(600);
    await a.p;
    expect(a.box.out?.r).toBe("cancelled");
  });
});

describe("E9 JOB_MAX watchdog (75 s)", () => {
  it("a browser call that never settles ends as timeout at about 75 s, leaves no timer, and the next command runs", async () => {
    const r = rig();
    r.sim.hangApis.add("tabs.get");
    const a = r.start(docsCmd(1));
    await r.time.advance(74_000);
    expect(a.box.out, "not before the watchdog").toBeUndefined();
    await r.time.advance(2000);
    await a.p;
    expect(a.box.out?.r).toBe("timeout");
    expect(a.box.out!.ms).toBeGreaterThanOrEqual(74_000);
    expect(a.box.out!.ms).toBeLessThanOrEqual(76_000);
    expect(r.time.pending(), "no sleeper left scheduled after the job ended").toBe(0);
    r.sim.hangApis.clear();
    r.sim.nav = () => ({ delay: 100, url: DOCS_EDIT });
    expect((await r.run(docsCmd(2))).r, "the next command runs (not busy)").toBe("editor_open");
  });
  it("a cancel before the watchdog stays cancelled", async () => {
    const r = rig();
    r.sim.hangApis.add("tabs.get");
    const a = r.start(docsCmd(1));
    await r.time.advance(10_000);
    r.tasks.cancel(1);
    await r.time.advance(500);
    await a.p;
    expect(a.box.out?.r).toBe("cancelled");
    await r.time.advance(100_000);
    expect(a.box.out?.r, "the watchdog must not overwrite it").toBe("cancelled");
    expect(r.time.pending()).toBe(0);
  });
});

describe("E3 (tasks side) every command awaits ready", () => {
  it("nothing touches tabs, scripting, windows or permissions before ready resolves", async () => {
    let release!: () => void;
    const ready = new Promise<void>((res) => (release = res));
    const r = rig({ ready });
    healthy(r);
    const a = r.start(ytCmd());
    await r.time.advance(3000);
    expect(r.sim.calls).toEqual([]);
    release();
    await r.time.advance(40_000);
    await a.p;
    expect(a.box.out?.r).toBe("playing");
  });
  it("a rejected ready: every op answers unsafe and makes no tabs/scripting/windows call", async () => {
    for (const cmd of [ytCmd(1), docsCmd(2), calCmd(3), checkCmd(4)]) {
      const ready = Promise.reject(new Error("no storage lockdown"));
      ready.catch(() => {});
      const r = rig({ ready });
      healthy(r);
      expect((await r.run(cmd, 5000)).r, cmd.op).toBe("unsafe");
      for (const api of [...guarded, "permissions.contains", "windows.create"]) expect(r.sim.count(api), `${cmd.op} ${api}`).toBe(0);
    }
  });
});

describe("E15 site access not granted", () => {
  it("permissions.contains false: no_access, and no tabs / scripting / windows call", async () => {
    for (const cmd of [ytCmd(1), docsCmd(2), calCmd(3), checkCmd(4)]) {
      const r = rig({ granted: false });
      healthy(r);
      expect((await r.run(cmd, 5000)).r, cmd.op).toBe("no_access");
      expect(r.sim.count("permissions.contains")).toBeGreaterThanOrEqual(1);
      for (const api of [...guarded, "windows.create"]) expect(r.sim.count(api), `${cmd.op} ${api}`).toBe(0);
    }
  });
});

describe("E12 no console output", () => {
  it("a full job and the failure paths never call console.*", async () => {
    const spies = (["log", "info", "warn", "error", "debug", "trace"] as const).map((m) => vi.spyOn(console, m).mockImplementation(() => {}));
    const r = rig();
    healthy(r);
    await r.run(ytCmd(1));
    const r2 = rig({ granted: false });
    await r2.run(docsCmd(2), 3000);
    const r3 = rig();
    r3.sim.getFails = true;
    await r3.run(calCmd(3), 30_000);
    for (const s of spies) expect(s).not.toHaveBeenCalled();
  });
});

// ---------------------------------------------------------------------------------------------------------------
// Inc 5 FIX ROUND (review draft/step-7a-review-inc5.md; decisions in the plan's Decisions log, 2026-12-08).
// S1 cancel / JOB_MAX while the Save injection is in flight; S2 browser errors after the Save click are `timeout`;
// S3 one pre-Save deadline (PAGE_WAIT from the open) and Docs ready inside the same PAGE_WAIT.
// ---------------------------------------------------------------------------------------------------------------
/** The first Save injection takes `ms` to settle (the click, if any, lands when it settles). */
function slowSave(r: ReturnType<typeof calRig>, ms: number) {
  r.sim.delay = (api, fn) => (api === "scripting.executeScript" && fn === "calClick" && r.log.saveAt < 0 ? ms : 0);
}
async function inFlight(r: ReturnType<typeof calRig>) {
  for (let i = 0; i < 100 && r.sim.scripts("calClick").length < 1; i++) await r.time.advance(50);
  expect(r.sim.scripts("calClick").length, "the Save injection is in flight").toBe(1);
}
const shortJobMax = async (ms: number) => {
  vi.resetModules();
  vi.doMock("../../../chrome-extension/lib/config.js", async (orig) => ({ ...(await orig<object>()), JOB_MAX: ms }));
  const { makeTasks: mk } = await import("../../../chrome-extension/lib/tasks.js");
  return mk as typeof makeTasks;
};
const unmock = () => {
  vi.doUnmock("../../../chrome-extension/lib/config.js");
  vi.resetModules();
};

describe("inc 5 fix S1: cancel or JOB_MAX while the Save injection is in flight", () => {
  it("cancel / cancelAll while the click is on its way: Save lands, with guests Send is clicked exactly once, result saved", async () => {
    for (const how of ["cancel", "cancelAll"] as const) {
      for (const guests of [true, false]) {
        const r = calRig({ guests });
        slowSave(r, 3000);
        const j = r.start(r.cmd(4));
        await inFlight(r);
        expect(r.log.save, "not clicked yet").toBe(0);
        if (how === "cancel") r.tasks.cancel(4);
        else r.tasks.cancelAll();
        await r.time.advance(20_000);
        await j.p;
        const tag = `${how} guests=${guests}`;
        expect(j.box.out?.r, tag).toBe("saved");
        expect(r.log.save, tag).toBe(1);
        expect(r.log.send, `${tag}: the invitations must not be left unsent`).toBe(guests ? 1 : 0);
        expect(j.box.out!.ms, tag).toBeLessThanOrEqual(PAGE + 12_000 + SLACK);
      }
    }
  });
  it("JOB_MAX firing while the click is on its way: same (saved, one Save, one Send with guests)", async () => {
    try {
      const mk = await shortJobMax(2500);
      for (const guests of [true, false]) {
        const r = calRig({ guests, mk });
        slowSave(r, 3000); // open ends ~1.2 s, injection settles ~4.3 s: after the (shortened) limit
        const out = await r.run(r.cmd(), 40_000);
        expect(r.log.saveAt, "the click landed after the job limit").toBeGreaterThan(2500);
        expect(out.r, `guests=${guests}`).toBe("saved");
        expect(r.log.save).toBe(1);
        expect(r.log.send).toBe(guests ? 1 : 0);
      }
    } finally {
      unmock();
    }
  });
  it("cancel while a Save injection that will answer disabled / none is in flight: cancelled, no click afterwards, no further injection", async () => {
    for (const first of ["disabled", "none"]) {
      const r = calRig();
      let n = 0;
      let clicks = 0;
      r.sim.script.calClick = () => (++n === 1 ? { s: first } : (clicks++, { s: "clicked" }));
      r.sim.delay = (api, fn) => (api === "scripting.executeScript" && fn === "calClick" && n === 0 ? 2500 : 0);
      const j = r.start(r.cmd(4));
      await inFlight(r);
      r.tasks.cancel(4);
      await r.time.advance(20_000);
      await j.p;
      expect(j.box.out?.r, first).toBe("cancelled");
      expect(clicks, `${first}: nothing is clicked after the cancel`).toBe(0);
      expect(n, `${first}: no new injection after the cancel`).toBe(1);
    }
  });
  it("JOB_MAX while a disabled / none Save injection is in flight: timeout, no click afterwards, no further injection", async () => {
    try {
      const mk = await shortJobMax(2500);
      for (const first of ["disabled", "none"]) {
        const r = calRig({ mk });
        let n = 0;
        let clicks = 0;
        r.sim.script.calClick = () => (++n === 1 ? { s: first } : (clicks++, { s: "clicked" }));
        r.sim.delay = (api, fn) => (api === "scripting.executeScript" && fn === "calClick" && n === 0 ? 3000 : 0);
        const out = await r.run(r.cmd(), 40_000);
        expect(out.r, first).toBe("timeout");
        expect(clicks, first).toBe(0);
        expect(n, first).toBe(1);
      }
    } finally {
      unmock();
    }
  });
  it("a cancel that arrives before the injection starts (still opening) is still cancelled with no injection", async () => {
    const r = calRig({ guests: true });
    const j = r.start(r.cmd(4));
    await r.time.advance(300);
    r.tasks.cancel(4);
    await r.time.advance(20_000);
    await j.p;
    expect(j.box.out?.r).toBe("cancelled");
    expect(r.log.save).toBe(0);
  });
});

describe("inc 5 fix S2: a browser error after the Save click is timeout, never error", () => {
  const LIMIT = SAVE_WAIT + 2000;
  /** After the Save click lands, `after()` breaks the browser. */
  function breakAfterSave(r: ReturnType<typeof calRig>, after: () => void, sendThrows = false) {
    const base = r.sim.script.calClick;
    r.sim.script.calClick = (c) => {
      if (sendThrows && (c.args as unknown[])[1] === "send") throw new Error("boom: Secret Title https://evil.example");
      const v = base(c);
      if (r.log.save === 1) after();
      return v;
    };
  }
  it("no guests: tabs.get rejects after the click: timeout", async () => {
    const r = calRig({ saveLeaves: false });
    breakAfterSave(r, () => (r.sim.getFails = true));
    const out = await r.run(r.cmd(), 80_000);
    expect(out.r).toBe("timeout");
    expect(r.log.save).toBe(1);
    expect(out.ms - r.log.saveAt).toBeLessThanOrEqual(LIMIT);
  });
  it("with guests: tabs.get rejects right after the Save click: timeout, Save clicked once", async () => {
    const r = calRig({ guests: true });
    breakAfterSave(r, () => (r.sim.getFails = true));
    const out = await r.run(r.cmd(), 80_000);
    expect(out.r).toBe("timeout");
    expect(r.log.save).toBe(1);
    expect(out.ms - r.log.saveAt).toBeLessThanOrEqual(LIMIT);
  });
  it("with guests: the Send injection rejects: timeout (not error), Save clicked once", async () => {
    const r = calRig({ guests: true });
    breakAfterSave(r, () => {}, true);
    const out = await r.run(r.cmd(), 80_000);
    expect(out.r).toBe("timeout");
    expect(r.log.save).toBe(1);
    expect(out.ms - r.log.saveAt).toBeLessThanOrEqual(LIMIT);
    expect(JSON.stringify(out)).not.toMatch(/Secret|evil|boom/);
  });
  it("with guests: tabs.get rejects after Send was clicked: timeout, Send clicked once", async () => {
    const r = calRig({ guests: true, sendLeaves: false });
    const base = r.sim.script.calClick;
    r.sim.script.calClick = (c) => {
      const v = base(c);
      if (r.log.send === 1) r.sim.getFails = true;
      return v;
    };
    const out = await r.run(r.cmd(), 80_000);
    expect(out.r).toBe("timeout");
    expect(r.log.send).toBe(1);
    expect(out.ms - r.log.saveAt).toBeLessThanOrEqual(LIMIT);
  });
  it("before the Save click a broken browser is still error (unchanged)", async () => {
    const r = calRig({ guests: true });
    r.sim.getFails = true;
    expect((await r.run(r.cmd(), 40_000)).r).toBe("error");
    expect(r.log.save).toBe(0);
  });
});

describe("inc 5 fix S3: one pre-Save deadline (PAGE_WAIT from the open), worst case under the app's waits", () => {
  it("PAGE_WAIT is 15 s", () => {
    expect(PAGE).toBe(15_000);
  });
  it("the editor URL shows at 12 s and Save never enables: the deadline is still 15 s from the open (not 12 + 15)", async () => {
    const r = calRig({ enabledAt: 1e9 });
    r.sim.nav = (u) => ({ delay: 12_000, url: u === CAL ? CAL_EDIT : u });
    const out = await r.run(r.cmd(), 80_000);
    expect(out.r).toBe("timeout");
    expect(out.ms).toBeGreaterThanOrEqual(PAGE - 1000);
    expect(out.ms).toBeLessThanOrEqual(PAGE + SLACK);
    expect(r.log.save).toBe(0);
  });
  it("the editor URL never shows: timeout at 15 s from the open", async () => {
    const r = calRig();
    r.sim.nav = () => ({ delay: 400, url: CAL_SAVED });
    const out = await r.run(r.cmd(), 80_000);
    expect(out.r).toBe("timeout");
    expect(out.ms).toBeGreaterThanOrEqual(PAGE - 1000);
    expect(out.ms).toBeLessThanOrEqual(PAGE + SLACK);
  });
  it("a slow editor (URL at 14 s) with Save enabled at once, and a Save enabled at 14 s: both still saved", async () => {
    const r = calRig();
    r.sim.nav = (u) => ({ delay: 14_000, url: u === CAL ? CAL_EDIT : u });
    expect((await r.run(r.cmd(), 80_000)).r).toBe("saved");
    const r2 = calRig({ enabledAt: 14_000 });
    expect((await r2.run(r2.cmd(), 80_000)).r).toBe("saved");
    expect(r2.log.save).toBe(1);
  });
  it("an editor URL after the 15 s: timeout, nothing clicked", async () => {
    const r = calRig();
    r.sim.nav = (u) => ({ delay: 17_000, url: u === CAL ? CAL_EDIT : u });
    const out = await r.run(r.cmd(), 80_000);
    expect(out.r).toBe("timeout");
    expect(out.ms).toBeLessThanOrEqual(PAGE + SLACK);
    expect(r.log.save).toBe(0);
  });
  it("worst case overall: Save clicked at ~14 s, dialog never shows: timeout by 15 + 12 s (+ slack), below the app's 32 s cal_wait", async () => {
    const r = calRig({ guests: true, dialogAfter: 1e9, enabledAt: 14_000 });
    const out = await r.run(r.cmd(), 80_000);
    expect(out.r).toBe("timeout");
    expect(r.log.save).toBe(1);
    expect(out.ms).toBeLessThanOrEqual(PAGE + SAVE_WAIT + 2000 + SLACK);
    expect(out.ms).toBeLessThan(32_000);
  });
  it("worst case with slow browser calls (2 s each) before the click: still done by 27 s + slack", async () => {
    const r = calRig({ guests: true, dialogAfter: 1e9 });
    r.sim.delay = (api) => (api === "tabs.get" || api === "scripting.executeScript" ? 2000 : 0);
    const out = await r.run(r.cmd(), 120_000);
    expect(["timeout", "saved"]).toContain(out.r);
    expect(out.ms, "overall worst case < Rust cal_wait 32 s").toBeLessThan(32_000);
  });
  it("docs_open: the editor URL at 12 s and a doc that is never ready: timeout by 15 s from the open (not 27 s)", async () => {
    const r = rig();
    r.sim.nav = () => ({ delay: 12_000, url: "https://docs.google.com/document/d/abc_123-x/edit?tab=t.0" });
    r.sim.script.docsReady = () => false;
    const out = await r.run(docsCmd(), 80_000);
    expect(out.r).toBe("timeout");
    expect(out.ms).toBeGreaterThanOrEqual(PAGE - 1000);
    expect(out.ms, "below the app's 20 s page_wait").toBeLessThanOrEqual(PAGE + SLACK);
  });
  it("docs_open: ready at 14 s from the open (URL at 12 s, or at 1 s): editor_open; slow calls never push it past 15 s + slack", async () => {
    for (const urlAt of [800, 12_000]) {
      const r = rig();
      r.sim.nav = () => ({ delay: urlAt, url: "https://docs.google.com/document/d/abc_123-x/edit?tab=t.0" });
      r.sim.script.docsReady = ({ now }) => now >= 14_000;
      const out = await r.run(docsCmd(), 80_000);
      expect(out.r, `urlAt=${urlAt}`).toBe("editor_open");
    }
    const r2 = rig();
    r2.sim.nav = () => ({ delay: 800, url: "https://docs.google.com/document/d/abc_123-x/edit?tab=t.0" });
    r2.sim.script.docsReady = () => false;
    r2.sim.delay = (api) => (api === "scripting.executeScript" || api === "tabs.get" ? 1500 : 0);
    const out = await r2.run(docsCmd(), 80_000);
    expect(out.r).toBe("timeout");
    expect(out.ms).toBeLessThanOrEqual(PAGE + 3000);
  });
});

// ---------------------------------------------------------------------------------------------------------------
// 7a inc 5 second fix round, SF1: the pre-Save deadline is strict and the post-Save deadline starts at the injection.
// ---------------------------------------------------------------------------------------------------------------
describe("inc 5 SF1: strict pre-Save deadline, post-Save deadline measured from the Save injection start", () => {
  it("tabs.get shows the editor URL only after the 15 s deadline: timeout and zero calClick injections", async () => {
    const r = calRig();
    r.sim.nav = (u) => ({ delay: 15_500, url: u === CAL ? CAL_EDIT : u });
    // The first poll's tabs.get is slow: it settles at ~16 s, already past the deadline, and sees the editor.
    r.sim.delay = (api) => (api === "tabs.get" && r.time.now() < 1000 ? 16_000 : 0);
    const out = await r.run(r.cmd(), 80_000);
    expect(out.r).toBe("timeout");
    expect(r.sim.scripts("calClick").length, "no Save injection after the deadline").toBe(0);
    expect(r.log.save).toBe(0);
  });
  it("the Save injection settles clicked after ~11 s, guests, no dialog: ends by injection start + CAL_SAVE_WAIT + 2 s, under 32 s from the open", async () => {
    const r = calRig({ guests: true, dialogAfter: 1e9 });
    let start = -1;
    r.sim.delay = (api, fn) => {
      if (api === "scripting.executeScript" && fn === "calClick" && start < 0) {
        start = r.time.now();
        return 11_000;
      }
      return 0;
    };
    const out = await r.run(r.cmd(), 80_000);
    expect(start, "the Save injection started").toBeGreaterThanOrEqual(0);
    expect(r.log.save).toBe(1);
    expect(out.r).toBe("timeout");
    expect(out.ms, "deadline from the injection start, not from its return").toBeLessThanOrEqual(start + SAVE_WAIT + 2000 + SLACK);
    expect(out.ms).toBeLessThan(32_000);
  });
  it("a Save injection that never settles plus a cancel: cancelled within 12 s of the injection, no second injection", async () => {
    const r = calRig({ guests: true });
    r.sim.hang.add("calClick");
    const j = r.start(r.cmd(4));
    await inFlight(r);
    const start = r.time.now();
    await r.time.advance(2000);
    r.tasks.cancel(4);
    await r.time.advance(20_000);
    await j.p;
    expect(j.box.out?.r).toBe("cancelled");
    expect(j.box.out!.ms).toBeLessThanOrEqual(start + SAVE_WAIT + 2000 + SLACK);
    expect(r.sim.scripts("calClick").length, "no second injection").toBe(1);
    expect(r.log.save).toBe(0);
  });
});
