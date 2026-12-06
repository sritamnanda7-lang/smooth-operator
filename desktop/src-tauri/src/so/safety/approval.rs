// SPDX-License-Identifier: FSL-1.1-MIT
//! Approvals: a `Grant` is a one-use ticket only the `Desk` can make. The desk holds the one pending
//! approval, the epoch (a counter proving nothing changed meanwhile) and the swallow set.
//! 7a stub: bodies are `todo!()`.

#![allow(dead_code)] // 7a stub: wired in later increments; remove when implemented

use super::activity::Activity;
use crate::so::brain::plan::Step;
use crate::so::hotkey::watcher::Clock;
use crate::so::panel::ReviewView;
use crate::so::settings::HotkeyChoice;
use chrono::{DateTime, Utc};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub type ApprovalId = u64;

/// A chord = the hotkey held with this key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChordKey {
    Enter,
    Esc,
}

/// Calendar values computed once at park time; the review and the resume use only this.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frozen {
    pub url: String,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub when: String,
}

/// The rest of a task, waiting for the user's OK.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parked {
    pub steps: Vec<Step>,
    pub at: usize,
    pub draft: Option<String>,
    pub cal: Option<Frozen>,
    pub retries: u8,
    pub task: u32,
}

/// No derives and no public constructor: built only in this file.
#[allow(dead_code)] // 7a stub: `epoch` and `expires` are read once the desk exists
pub struct Grant {
    id: ApprovalId,
    epoch: u64,
    expires: Instant,
    /// Boxed so `Result<_, Grant>` stays small (clippy `result_large_err`); the public API is unchanged.
    parked: Box<Parked>,
}

impl Grant {
    pub fn id(&self) -> ApprovalId {
        self.id
    }
    pub fn parked(&self) -> &Parked {
        &self.parked
    }
    pub fn into_parked(self) -> Parked {
        *self.parked
    }
}

/// Why a press did nothing.
#[derive(Debug, PartialEq, Eq)]
pub enum Why {
    NonePending,
    NotVisible,
    Held,
    Expired,
    RiskChanged,
    Busy,
}

pub enum Decision {
    Granted(Grant),
    Skipped { not_run: usize, line: String },
    Ignored(Why),
}

pub struct ApprovalConfig {
    pub arm_delay: Duration,
    pub ttl: Duration,
}

pub const APPROVAL: ApprovalConfig = ApprovalConfig { arm_delay: Duration::from_millis(700), ttl: Duration::from_secs(600) };

/// The keys the watcher drops while an approval is pending: {target+Return, target+KeypadEnter, target+Escape}.
pub trait SwallowSet: Send + Sync {
    fn fill(&self);
    fn empty(&self);
}

/// Lock order: `busy()` before the desk lock; never the panel while holding it.
pub struct Desk;

impl Desk {
    pub fn new(
        _cfg: ApprovalConfig,
        _clock: Arc<dyn Clock>,
        _swallow: Arc<dyn SwallowSet>,
        _log: Arc<dyn Activity>,
        _busy: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Arc<Self> {
        Arc::new(Desk)
    }
    /// Epoch+1; replaces an older approval (`Ev::Replaced`); fills the swallow set; starts the expiry thread.
    pub fn park(&self, _p: Parked) -> ApprovalId {
        todo!("7a stub")
    }
    /// Visibility only.
    pub fn shown(&self, _id: ApprovalId) {
        todo!("7a stub")
    }
    pub fn hidden(&self) {
        todo!("7a stub")
    }
    pub fn chord(&self, _k: ChordKey, _press_began: Instant) -> Decision {
        todo!("7a stub")
    }
    /// Puts a grant back (same epoch only); false and logged if the epoch moved.
    pub fn restore(&self, _g: Grant) -> bool {
        todo!("7a stub")
    }
    /// Timer thread: empties the swallow set and hides the review.
    pub fn expire_due(&self) -> bool {
        todo!("7a stub")
    }
    /// Stop: epoch+1, swallow set emptied.
    pub fn clear(&self) -> bool {
        todo!("7a stub")
    }
    pub fn parked(&self) -> Option<(ApprovalId, Parked)> {
        todo!("7a stub")
    }
}

/// The review text, built from `Parked` only.
pub fn review_view(_p: &Parked, _hotkey: HotkeyChoice) -> ReviewView {
    todo!("7a stub")
}
