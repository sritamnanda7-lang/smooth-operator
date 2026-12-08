// SPDX-License-Identifier: FSL-1.1-MIT
// Functions injected into a YouTube page with chrome.scripting.executeScript (isolated world). Only a
// function's source text is sent, so each one must stay self-contained: no imports, no closures, no
// browser extension API. They only read the page, except calClick (the one click in the extension: the
// Calendar Save button, or Send in the invitation dialog): no typing, no events. Page text is untrusted,
// so they return fixed words and small numbers, never a title, URL or video id read from the page text
// (the one id returned by ytScan passed an 11-character check inside the page function).

/** Selectors from the Z2/Z3 spike. `max` = how many result links ytScan looks at. */
export const SEL = {
  max: 60,
  results: "ytd-two-column-search-results-renderer",
  anchor: "ytd-video-renderer a[href^='/watch?v='], yt-lockup-view-model a[href^='/watch?v=']",
  item: "ytd-video-renderer, yt-lockup-view-model",
  skip: "ytd-ad-slot-renderer, ytd-promoted-video-renderer, ytd-display-ad-renderer, ytd-search-pyv-renderer, ytd-promoted-sparkles-web-renderer",
  live: "ytd-thumbnail-overlay-time-status-renderer[overlay-style='LIVE'], .badge-style-type-live-now",
  consent: "ytd-consent-bump-v2-lightbox, tp-yt-paper-dialog form[action*='consent.youtube.com']",
  video: "#movie_player video",
  adShowing: "#movie_player.ad-showing",
  // Spikes Y1/Y2/Y8 (2026-12-08): Calendar's Save button, the buttons of the invitation dialog, the Docs editor.
  calSave: `button#xSaveBu, button[aria-label="Save"]`,
  calSend: `[role="dialog"] button`,
  docsEditor: "#docs-editor .kix-appview-editor",
  docsFrame: "iframe.docs-texteventtarget-iframe",
  docsCursor: ".kix-cursor",
};

/** @returns {{s: "found", id: string} | {s: "none"} | {s: "wait"} | {s: "consent"}} */
export function ytScan(sel, expectedQuery) {
  try {
    if (document.querySelector(sel.consent)) return { s: "consent" };
    if (location.pathname !== "/results" || new URLSearchParams(location.search).get("search_query") !== expectedQuery) return { s: "wait" };
    const box = document.querySelector(sel.results);
    if (!box) return { s: "wait" };
    const anchors = Array.from(box.querySelectorAll(sel.anchor)).slice(0, sel.max);
    for (const a of anchors) {
      const href = a.getAttribute("href") || "";
      const m = /^\/watch\?v=([A-Za-z0-9_-]{11})(&|$)/.exec(href);
      // Skip real playlists only; live results carry list=RD... (radio mix) on normal videos.
      if (!m || /[?&]list=(?!RD)/.test(href)) continue;
      const item = a.closest(sel.item);
      if (!item || item.closest(sel.skip) || item.querySelector(sel.live)) continue;
      return { s: "found", id: m[1] };
    }
    return { s: "none" };
  } catch {
    return { s: "wait" };
  }
}

/** @returns {{s: "playing" | "ad" | "paused" | "none", t: number}} t = currentTime in seconds (0 if unknown) */
export function ytPlayer(sel, expectedId) {
  try {
    if (location.pathname !== "/watch" || new URLSearchParams(location.search).get("v") !== expectedId) return { s: "none", t: 0 };
    const v = document.querySelector(sel.video);
    if (!v) return { s: "none", t: 0 };
    const t = Number.isFinite(v.currentTime) ? v.currentTime : 0;
    if (document.querySelector(sel.adShowing)) return { s: "ad", t };
    if (v.paused) return { s: "paused", t };
    return { s: v.readyState >= 3 ? "playing" : "none", t };
  } catch {
    return { s: "none", t: 0 };
  }
}

/**
 * Calls the page's own video.play() once (only injected when TRY_PLAY is true). No click, no event.
 * play() may never settle, so wait for it at most half a second.
 * @returns {Promise<"played" | "novideo" | "mismatch" | "error">}
 */
export async function ytPlay(sel, expectedId) {
  try {
    if (location.pathname !== "/watch" || new URLSearchParams(location.search).get("v") !== expectedId) return "mismatch";
    const v = document.querySelector(sel.video);
    if (!v) return "novideo";
    let timer;
    const giveUp = new Promise((res) => {
      timer = setTimeout(res, 500);
    });
    try {
      await Promise.race([v.play(), giveUp]);
    } finally {
      clearTimeout(timer);
    }
    return "played";
  } catch {
    return "error";
  }
}

/**
 * Clicks Calendar's Save button (which = "save") or the "Send" button of the invitation dialog (which = "send"), once.
 * Nothing else is ever clicked. The page answers with a fixed word only.
 * @returns {{s: "clicked" | "none" | "disabled"}}
 */
export function calClick(sel, which) {
  try {
    if (location.hostname !== "calendar.google.com" || !location.pathname.includes("/r/eventedit")) return { s: "none" };
    const shown = (el) => {
      if (getComputedStyle(el).visibility === "hidden") return false;
      for (let n = el; n && n.nodeType === 1; n = n.parentElement) if (getComputedStyle(n).display === "none" || n.getAttribute("aria-hidden") === "true") return false;
      return true;
    };
    let button = null;
    if (which === "save") {
      button = Array.from(document.querySelectorAll(sel.calSave)).find(shown) || null;
    } else if (which === "send") {
      const ok = (b) => (b.textContent || "").trim() === "Send" && shown(b) && /send invitation emails/i.test((b.closest('[role="dialog"]') || {}).textContent || "");
      button = Array.from(document.querySelectorAll(sel.calSend)).find(ok) || null;
    }
    if (!button) return { s: "none" };
    if (button.disabled || button.getAttribute("aria-disabled") === "true") return { s: "disabled" };
    button.click();
    return { s: "clicked" };
  } catch {
    return { s: "none" };
  }
}

/** True when the Docs editor is on screen, its text-event iframe has the focus and the caret exists. @returns {boolean} */
export function docsReady(sel) {
  try {
    const active = document.activeElement;
    return !!document.querySelector(sel.docsEditor) && !!active && active.matches(sel.docsFrame) && !!document.querySelector(sel.docsCursor);
  } catch {
    return false;
  }
}
