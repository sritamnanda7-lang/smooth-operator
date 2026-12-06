// SPDX-License-Identifier: FSL-1.1-MIT
// F2/F3/F4/V1/V3: a real video (/watch, not /shorts, not an ad) is playing: not paused, currentTime moves.
import { pagesOn, shotOnFail, sleep } from "./_cdp.mjs";

export const id = "yt_playing";
export const AD_WAIT_MS = 30000;

const read = () => {
  const v = document.querySelector("video.html5-main-video") ?? document.querySelector("video");
  return {
    path: location.pathname,
    has: !!v,
    paused: v ? v.paused : true,
    muted: v ? v.muted || v.volume === 0 : false,
    t: v ? Math.round(v.currentTime * 10) : -1,
    ad: !!document.querySelector(".ad-showing, .ytp-ad-player-overlay"),
    live: !!document.querySelector(".ytp-live"),
    v: new URLSearchParams(location.search).get("v") ?? "",
  };
};

/** params: {allowMuted?: boolean, expectPaused?: boolean, notVideoId?: string, adWaitMs?: number (30000)}. Returns {pass, code, videoId}. */
export async function runCheck({ context }, params = {}) {
  const pages = pagesOn(context, "www.youtube.com", /^\/(watch|shorts\/)/);
  if (pages.length === 0) return { pass: false, code: "no_watch_tab" };
  const page = pages[0];
  let a = await page.evaluate(read);
  if (a.path.startsWith("/shorts/")) return { pass: false, code: "is_short" };
  // Ads (res=11 in the app log; .ad-showing in the player) are waited out, then reported as inconclusive, not a fail.
  const adWait = Number.isInteger(params.adWaitMs) ? Math.min(60000, Math.max(0, params.adWaitMs)) : AD_WAIT_MS;
  for (const t0 = Date.now(); a.ad && Date.now() - t0 < adWait; ) {
    await sleep(1000);
    a = await page.evaluate(read);
  }
  if (a.ad) return { pass: false, inconclusive: true, code: "ad_timeout" };
  if (!a.has) return { pass: false, code: "no_video_element" };
  if (params.notVideoId && a.v === params.notVideoId) return { pass: false, code: "same_video_as_before" };
  if (params.expectPaused) return { pass: a.paused, code: a.paused ? "paused" : "still_playing", videoId: a.v };
  await sleep(1500);
  const b = await page.evaluate(read);
  const moving = !b.paused && b.t > a.t;
  const loud = params.allowMuted || !b.muted;
  if (b.ad) return { pass: false, inconclusive: true, code: "ad_started", videoId: b.v };
  const pass = moving && loud;
  if (!pass) await shotOnFail(page, "yt_playing");
  return { pass, code: pass ? "playing" : !moving ? "not_advancing" : "muted", videoId: b.v };
}
