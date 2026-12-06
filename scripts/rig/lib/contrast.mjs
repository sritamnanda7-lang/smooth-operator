// SPDX-License-Identifier: FSL-1.1-MIT
// WCAG contrast for the F9 popup check. Pure.

/** Parses "rgb(r, g, b)" or "rgba(r, g, b, a)" (what getComputedStyle returns) into [r, g, b, a]. */
export function parseCssColor(s) {
  const m = /^rgba?\(\s*(\d{1,3})\s*,\s*(\d{1,3})\s*,\s*(\d{1,3})\s*(?:,\s*([\d.]+)\s*)?\)$/.exec(String(s).trim());
  if (!m) return null;
  const [r, g, b] = [m[1], m[2], m[3]].map(Number);
  if ([r, g, b].some((n) => n > 255)) return null;
  return [r, g, b, m[4] === undefined ? 1 : Number(m[4])];
}

const lin = (c) => {
  const s = c / 255;
  return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
};
export const luminance = ([r, g, b]) => 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);

/** Alpha-composite fg over an opaque bg. */
export const over = ([r, g, b, a], bg) => [0, 1, 2].map((i) => Math.round([r, g, b][i] * a + bg[i] * (1 - a)));

/** Contrast ratio of two CSS colors (bg must be opaque; fg alpha is composited). Returns a number >= 1, or null. */
export function contrastRatio(fgCss, bgCss) {
  const fg = parseCssColor(fgCss);
  const bg = parseCssColor(bgCss);
  if (!fg || !bg || bg[3] !== 1) return null;
  const f = fg[3] === 1 ? fg : over(fg, bg);
  const [l1, l2] = [luminance(f), luminance(bg)].sort((x, y) => y - x);
  return (l1 + 0.05) / (l2 + 0.05);
}

/** Readable = at least 4.5:1 (WCAG AA for normal text). */
export const isReadable = (fgCss, bgCss) => {
  const r = contrastRatio(fgCss, bgCss);
  return r !== null && r >= 4.5;
};
