// SPDX-License-Identifier: FSL-1.1-MIT
//! Builds the desk and the executor together, platform-neutral (`exec/real.rs` passes real parts, tests fakes).
//! Plan: draft/step-7a-plan.md (d), (f); review inc3 S5.

use super::activity::Activity;
use super::approval::{ApprovalConfig, Desk, SwallowSet};
use crate::so::brain::draft::Writer;
use crate::so::exec::executor::{Browser, ChromeFront, Effects, Executor};
use crate::so::exec::ops::WallClock;
use crate::so::exec::paste::{FrontApp, Paster};
use crate::so::exec::ExecConfig;
use crate::so::hotkey::watcher::Clock;
use crate::so::rules::apps::AppCatalog;
use crate::so::rules::hands::{AppLauncher, MediaKeys};
use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;

/// Everything the executor needs except the two pieces `wire` makes itself: the desk, and the log it shares.
pub struct Parts {
    pub browser: Arc<dyn Browser>,
    pub chrome: Arc<dyn ChromeFront>,
    pub media: Arc<dyn MediaKeys>,
    pub apps: Arc<dyn AppCatalog>,
    pub launcher: Arc<dyn AppLauncher>,
    pub wall: Arc<dyn WallClock>,
    pub clock: Arc<dyn Clock>,
    pub sleep: Arc<dyn Fn(Duration) + Send + Sync>,
    pub writer: Arc<dyn Writer>,
    pub paster: Arc<dyn Paster>,
    pub front: Arc<dyn FrontApp>,
}

/// The two values the desk and the executor both hold: the swallowed-key set and the activity log.
pub struct Shared {
    pub swallow: Arc<dyn SwallowSet>,
    pub log: Arc<dyn Activity>,
}

/// What the app keeps from the wiring: the executor, its desk and the one activity log (the sink also counts into it).
pub struct Wired {
    pub exec: Arc<Executor>,
    pub desk: Arc<Desk>,
    pub log: Arc<dyn Activity>,
}

/// The desk's "is a task running?" is the executor's own `busy`. The desk is made first (the executor owns it),
/// so it reaches the executor through a `Weak` (a pointer that does not keep its target alive) filled in after:
/// no cycle, and nothing is kept alive twice. Before the fill, or after the executor is gone, it says "free".
pub fn wire(
    parts: Parts,
    shared: Shared,
    approval: ApprovalConfig,
    cfg: ExecConfig,
) -> (Arc<Desk>, Arc<Executor>) {
    let cell: Arc<OnceLock<Weak<Executor>>> = Arc::new(OnceLock::new());
    let theirs = cell.clone();
    let busy = Arc::new(move || {
        theirs
            .get()
            .and_then(Weak::upgrade)
            .is_some_and(|e| e.busy())
    });
    let desk = Desk::new(
        approval,
        parts.clock.clone(),
        shared.swallow,
        shared.log.clone(),
        busy,
    );
    let fx = Effects {
        browser: parts.browser,
        chrome: parts.chrome,
        media: parts.media,
        apps: parts.apps,
        launcher: parts.launcher,
        wall: parts.wall,
        clock: parts.clock,
        sleep: parts.sleep,
        writer: parts.writer,
        paster: parts.paster,
        front: parts.front,
        log: shared.log,
        desk: desk.clone(),
    };
    let exec = Executor::new(fx, cfg);
    let _ = cell.set(Arc::downgrade(&exec));
    (desk, exec)
}

// Built by `exec/real.rs` (macOS only); this reference keeps `wire` compiled on other platforms without a
// dead-code warning and without an allow (same trick as `so/mod.rs`).
const _: () = {
    let _ = wire;
};
