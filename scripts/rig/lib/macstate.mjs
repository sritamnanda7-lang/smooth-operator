// SPDX-License-Identifier: FSL-1.1-MIT
// Compares two macstate.js snapshots (plan R5). Pure. Snapshots hold a bundle id, cursor integers and clipboard
// change count + digest: never text.

const isInt = Number.isInteger;

export function validateSnapshot(s) {
  if (!s || typeof s !== "object") throw new Error("snapshot is not an object");
  if (typeof s.front !== "string" || !/^[\w.-]*$/.test(s.front)) throw new Error("front must be a bundle id");
  if (!isInt(s.cursor?.x) || !isInt(s.cursor?.y)) throw new Error("cursor must be integer x and y");
  if (!isInt(s.clip?.count) || s.clip.count < 0) throw new Error("clip.count must be a non-negative integer");
  if (s.clip.sha256 !== null && !/^[A-Za-z0-9+/=]{44}$/.test(s.clip.sha256 ?? "")) throw new Error("clip.sha256 must be null or a base64 SHA-256");
  for (const k of Object.keys(s)) if (!["front", "cursor", "clip", "ts"].includes(k)) throw new Error(`unexpected field ${k}`);
  return s;
}

/**
 * @param {object} before
 * @param {object} after
 * @param {{allowFront?: string[], cursorTolerance?: number}} opts allowFront = bundle ids the front app may change to
 * @returns {{frontChanged: boolean, frontAllowed: boolean, cursorMoved: boolean, clipChanged: boolean, clipRestored: boolean}}
 */
export function diffState(before, after, { allowFront = [], cursorTolerance = 0 } = {}) {
  validateSnapshot(before);
  validateSnapshot(after);
  const frontChanged = before.front !== after.front;
  const dx = Math.abs(before.cursor.x - after.cursor.x);
  const dy = Math.abs(before.cursor.y - after.cursor.y);
  return {
    frontChanged,
    frontAllowed: !frontChanged || allowFront.includes(after.front),
    cursorMoved: dx > cursorTolerance || dy > cursorTolerance,
    clipChanged: before.clip.count !== after.clip.count,
    // The change count may go up (paste + restore writes twice) while the content comes back identical.
    clipRestored: before.clip.sha256 === after.clip.sha256,
  };
}
