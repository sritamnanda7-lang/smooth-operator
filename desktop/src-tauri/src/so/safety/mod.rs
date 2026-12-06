// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 7a: risk, approval, block list, stop and the activity log. Plan: draft/step-7a-plan.md.
//! Interface stubs only: bodies are `todo!()` until the tests exist.

#![allow(dead_code)] // 7a stub: wired in later increments; remove when implemented

pub mod activity;
pub mod approval;
pub mod risk;

use approval::ChordKey;
use std::time::Instant;

/// What the key watcher may call (a "trait" is a list of functions a type promises to have; tests
/// plug in fakes). Real: runs on the watcher thread, never blocks, inside `catch_unwind`;
/// a `Granted` approval spawns the `so-resume` thread (`try_resume`; on `Err` or a failed spawn: `restore`).
pub trait Controls: Send + Sync {
    fn chord(&self, k: ChordKey, press_began: Instant);
    fn stop(&self) -> bool;
}
