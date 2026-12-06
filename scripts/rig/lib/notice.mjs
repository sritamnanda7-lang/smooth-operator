// SPDX-License-Identifier: FSL-1.1-MIT
// Pure helper for cleanup.mjs: which one-button notices may be dismissed. No Playwright import.

/** Accessible names of a harmless "dismiss this notice" button. Anything else (Delete, Send, ...) is never clicked. */
export function isDismissName(name) {
  return /^(got it|ok|dismiss|no thanks)$/i.test(String(name ?? "").trim());
}
