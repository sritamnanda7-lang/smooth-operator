// SPDX-License-Identifier: FSL-1.1-MIT
// Shared read-only helpers for rig checks (plan R4). Connects to the test browser started by browser.sh and
// run.sh. No page is created, navigated or changed. Output of every check is booleans, integers and short codes.
import { readFileSync, statSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { chromium } from "playwright-core";

export const RIG_DIR = process.env.SO_RIG_DIR ?? join(homedir(), "so-rig");
export const SHOTS_DIR = join(RIG_DIR, "shots");

/** ws endpoint from the profile's DevToolsActivePort (line 1 = port, line 2 = browser path). */
export function endpointFromActivePort(text) {
  const [port, path] = text.split("\n");
  if (!/^\d{2,5}$/.test(port ?? "") || !(path ?? "").startsWith("/devtools/browser/")) throw new Error("bad DevToolsActivePort");
  return "ws://127.0.0.1:" + port + path.trim();
}

export async function connect() {
  const file = join(RIG_DIR, "profile", "DevToolsActivePort");
  if (statSync(file).mtimeMs < Date.now() - 6 * 3600 * 1000) throw new Error("DevToolsActivePort is stale: is the test browser running?");
  const browser = await chromium.connectOverCDP(endpointFromActivePort(readFileSync(file, "utf8")));
  const context = browser.contexts()[0];
  if (!context) throw new Error("no browser context");
  return { browser, context };
}

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** Open pages whose URL host matches and whose path matches (URL parsing, never string search). */
export function pagesOn(context, host, pathRe = /./) {
  return context.pages().filter((p) => {
    try {
      const u = new URL(p.url());
      return u.protocol === "https:" && u.hostname === host && pathRe.test(u.pathname);
    } catch {
      return false;
    }
  });
}

/** Screenshot to ~/so-rig/shots (0700 dir made by browser.sh). Never committed, never printed. */
export async function shotOnFail(page, name) {
  try {
    await page.screenshot({ path: join(SHOTS_DIR, name + "-" + Date.now() + ".png") });
  } catch {
    /* the verdict matters more than the picture */
  }
}
