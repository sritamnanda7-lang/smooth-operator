// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 7a: the Docs text writer. One AI call returns plain text (no schema); Rust cleans it and the
//! review panel shows it before anything is pasted. 7a stub: bodies are `todo!()`.

use super::brain::Brain;
use super::provider::ReplyFormat;
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftError {
    NoKey,
    Keychain,
    Offline,
    Timeout,
    KeyInvalid,
    Busy,
    Limit,
    BadReply,
    Failed,
}

/// The AI as the executor sees it: a topic and a word count in, text out. Tests plug in fakes.
pub trait Writer: Send + Sync {
    fn draft(&self, topic: &str, words: u16) -> Result<String, DraftError>;
}

pub const DEFAULT_WORDS: u16 = 300;
pub const MAX_DRAFT_CHARS: usize = 16_000;
/// Most words a draft may ask for (a larger count is clamped to this).
pub const MAX_WORDS: u16 = 2_000;
/// Total time for one draft call, retries included.
pub const DRAFT_TOTAL: Duration = Duration::from_secs(35);

/// The real Writer: one text call through the plan `Brain`, so both share the provider list, the in-flight
/// slot, the 120/h limit and the one `TimedKeys` the Brain holds (no second Keychain reader).
pub struct BrainWriter {
    pub brain: Arc<Brain>,
}

impl BrainWriter {
    pub fn new(brain: Arc<Brain>) -> Self {
        BrainWriter { brain }
    }
}

impl Writer for BrainWriter {
    fn draft(&self, _topic: &str, _words: u16) -> Result<String, DraftError> {
        let _ = &self.brain;
        todo!("7a stub")
    }
}

/// The request format for `words` (0 means `DEFAULT_WORDS`; above `MAX_WORDS` is clamped):
/// `max_tokens = min(words * 2 + 200, 4500)`, `total = DRAFT_TOTAL`.
pub fn draft_format(_words: u16) -> ReplyFormat {
    todo!("7a stub")
}

/// Removes hidden characters (except `\n`), CRLF becomes `\n`; 1..=16,000 characters or `BadReply`.
pub fn clean_draft(_raw: &str) -> Result<String, DraftError> {
    todo!("7a stub")
}

// 7a stub: wired in increment 4. Naming the items here keeps them compiled without a dead-code allow
// (same reference trick as so/mod.rs). Remove with the stub.
const _: () = {
    let _ = [DraftError::NoKey, DraftError::Keychain, DraftError::Offline, DraftError::KeyInvalid, DraftError::Busy, DraftError::Limit];
    let _ = clean_draft;
    let _ = BrainWriter::new;
    let _ = draft_format;
    let _ = [MAX_WORDS];
    let _ = DRAFT_TOTAL;
};
