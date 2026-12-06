// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 7a: paste text into the front Chrome tab and give the user's clipboard back. Snapshot, write,
//! `ready()`, re-check, Cmd+V, settle, restore. 7a stub: `MacPaster` fails closed until increment 4.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteError {
    NotChrome,
    NotFront,
    ClipboardTooBig,
    Clipboard,
    Keys,
    Stopped,
}

pub trait Paster: Send + Sync {
    /// Snapshot, write (transient/concealed markers), `ready()`, stop and `changeCount` re-check, Cmd+V,
    /// settle, restore.
    fn paste(&self, text: &str, ready: &dyn Fn() -> Result<(), PasteError>, stop: &AtomicBool) -> Result<(), PasteError>;
}

pub trait FrontApp: Send + Sync {
    fn is_chrome(&self) -> bool;
}

/// Real: Handy's `input::send_paste_ctrl_v` through `EnigoState`, on the main thread.
pub trait KeyPoster: Send + Sync {
    fn cmd_v(&self) -> Result<(), ()>;
}

/// How long after Cmd+V the clipboard is restored (spike Y3: 1 s kept).
pub const PASTE_SETTLE: Duration = Duration::from_secs(1);
pub const MAX_CLIP_BYTES: usize = 50 * 1024 * 1024;

/// `board` = a named pasteboard for tests; `None` = the general one, looked up per call.
pub struct MacPaster {
    pub board: Option<String>,
    pub keys: Arc<dyn KeyPoster>,
    pub sleep: Arc<dyn Fn(Duration) + Send + Sync>,
}

impl Paster for MacPaster {
    /// Interim (7a increment 4 writes the real one): fails closed, nothing is copied or pasted.
    fn paste(&self, _text: &str, _ready: &dyn Fn() -> Result<(), PasteError>, _stop: &AtomicBool) -> Result<(), PasteError> {
        Err(PasteError::Keys)
    }
}

// 7a stub: wired in increment 4. Naming the items here keeps them compiled without a dead-code allow
// (same reference trick as so/mod.rs). Remove with the stub.
const _: () = {
    let _ = [PasteError::ClipboardTooBig, PasteError::Clipboard, PasteError::Keys];
    let _: Option<&dyn KeyPoster> = None;
    let _ = PASTE_SETTLE;
    let _ = MAX_CLIP_BYTES;
    let _ = |p: &MacPaster| {
        let _ = (&p.board, &p.keys, &p.sleep);
    };
    let _ = <dyn KeyPoster>::cmd_v;
};
