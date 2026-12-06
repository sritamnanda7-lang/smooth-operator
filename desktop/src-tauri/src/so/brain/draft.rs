// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 7a: the Docs text writer. One AI call returns plain text (no schema); Rust cleans it and the
//! review panel shows it before anything is pasted. 7a stub: bodies are `todo!()`.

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

/// Removes hidden characters (except `\n`), CRLF becomes `\n`; 1..=16,000 characters or `BadReply`.
pub fn clean_draft(_raw: &str) -> Result<String, DraftError> {
    todo!("7a stub")
}

// 7a stub: wired in increment 4. Naming the items here keeps them compiled without a dead-code allow
// (same reference trick as so/mod.rs). Remove with the stub.
const _: () = {
    let _ = [DraftError::NoKey, DraftError::Keychain, DraftError::Offline, DraftError::KeyInvalid, DraftError::Busy, DraftError::Limit];
    let _ = clean_draft;
};
