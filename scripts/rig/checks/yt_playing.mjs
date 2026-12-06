// SPDX-License-Identifier: FSL-1.1-MIT
// F2/F3/F4/V1/V3: a real video (/watch, not /shorts, not an ad) is playing: not paused, currentTime moves.
import { pagesOn, shotOnFail, sleep } from "./_cdp.mjs";

export const id = "yt_playing";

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

/** params: {allowMuted?: boolean, expectPaused?: boolean, notVideoId?: string}. Returns {pass, code, videoId}. */
export async function runCheck({ context }, params = {}) {
  const pages = pagesOn(context, "www.youtube.com", /^\/(watch|shorts\/)/);
  if (pages.length === 0) return { pass: false, code: "no_watch_tab" };
  const page = pages[0];
  const a = await page.evaluate(read);
  if (a.path.startsWith("/shorts/")) return { pass: false, code: "is_short" };
  if (!a.has) return { pass: false, code: "no_video_element" };
  if (a.ad) return { pass: false, code: "ad_showing" };
  if (params.notVideoId && a.v === params.notVideoId) return { pass: false, code: "same_video_as_before" };
  if (params.expectPaused) return { pass: a.paused, code: a.paused ? "paused" : "still_playing", videoId: a.v };
  await sleep(1500);
  const b = await page.evaluate(read);
  const moving = !b.paused && b.t > a.t;
  const loud = params.allowMuted || !b.muted;
  const pass = moving && loud && !b.ad;
  if (!pass) await shotOnFail(page, "yt_playing");
  return { pass, code: pass ? "playing" : !moving ? "not_advancing" : b.ad ? "ad_showing" : "muted", videoId: b.v };
}
