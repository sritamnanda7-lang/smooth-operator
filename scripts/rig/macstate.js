// SPDX-License-Identifier: FSL-1.1-MIT
// Mac state snapshot for the rig (plan R5). Run: osascript -l JavaScript scripts/rig/macstate.js <salt>
// Prints one JSON line: frontmost app bundle id, cursor position (integers), pasteboard change count and a
// HMAC-SHA256 (base64) of the plain-text flavour, keyed with a per-run salt given as the first argument (a plain
// hash of a short clipboard could be guessed offline; a salted one is only comparable within one run; the field is
// still called `sha256` in the snapshot). The text itself is never read into a JS string and never
// printed. Uses the ObjC bridge only (AppKit, CCHmac bound from libSystem): no System Events, so no Automation prompt.
ObjC.import("AppKit");
// CommonCrypto has no bridge-support file on macOS 26 (ObjC.import fails: -2700), so CCHmac (libSystem) is bound
// directly. kCCHmacAlgSHA256 = 2 (CommonHMAC.h).
ObjC.bindFunction("CCHmac", ["void", ["int", "void *", "unsigned long", "void *", "unsigned long", "void *"]]);
const kCCHmacAlgSHA256 = 2;

function run(argv) {
  const salt = argv && argv.length > 0 ? String(argv[0]) : "";
  if (salt.length < 16) throw new Error("macstate: pass a per-run salt (16+ characters) as the first argument");
  const front = $.NSWorkspace.sharedWorkspace.frontmostApplication;
  const bundle = front && front.bundleIdentifier ? ObjC.unwrap(front.bundleIdentifier) : "";
  const loc = $.NSEvent.mouseLocation;
  const pb = $.NSPasteboard.generalPasteboard;
  let digest = null;
  const data = pb.dataForType($.NSPasteboardTypeString);
  if (data && !data.isNil() && data.length > 0) {
    const key = $(salt).dataUsingEncoding($.NSUTF8StringEncoding);
    const out = $.NSMutableData.dataWithLength(32);
    $.CCHmac(kCCHmacAlgSHA256, key.bytes, key.length, data.bytes, data.length, out.mutableBytes);
    digest = ObjC.unwrap(out.base64EncodedStringWithOptions(0));
  }
  return JSON.stringify({
    front: bundle || "",
    cursor: { x: Math.round(loc.x), y: Math.round(loc.y) },
    clip: { count: Number(pb.changeCount), sha256: digest },
    ts: Math.round(Date.now() / 1000),
  });
}
