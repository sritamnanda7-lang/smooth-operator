// SPDX-License-Identifier: FSL-1.1-MIT
// Mac state snapshot for the rig (plan R5). Run: osascript -l JavaScript scripts/rig/macstate.js
// Prints one JSON line: frontmost app bundle id, cursor position (integers), pasteboard change count and a
// SHA-256 digest (base64) of the plain-text flavour. The text itself is never read into a JS string and never
// printed. Uses the ObjC bridge only (AppKit, CommonCrypto): no System Events, so no Automation prompt.
ObjC.import("AppKit");
ObjC.import("CommonCrypto");

function run() {
  const front = $.NSWorkspace.sharedWorkspace.frontmostApplication;
  const bundle = front && front.bundleIdentifier ? ObjC.unwrap(front.bundleIdentifier) : "";
  const loc = $.NSEvent.mouseLocation;
  const pb = $.NSPasteboard.generalPasteboard;
  let digest = null;
  const data = pb.dataForType($.NSPasteboardTypeString);
  if (data && !data.isNil() && data.length > 0) {
    const out = $.NSMutableData.dataWithLength(32);
    $.CC_SHA256(data.bytes, data.length, out.mutableBytes);
    digest = ObjC.unwrap(out.base64EncodedStringWithOptions(0));
  }
  return JSON.stringify({
    front: bundle || "",
    cursor: { x: Math.round(loc.x), y: Math.round(loc.y) },
    clip: { count: Number(pb.changeCount), sha256: digest },
    ts: Math.round(Date.now() / 1000),
  });
}
