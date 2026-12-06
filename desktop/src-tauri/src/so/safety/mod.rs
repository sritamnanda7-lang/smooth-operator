// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 7a: risk, approval, block list, stop and the activity log. Plan: draft/step-7a-plan.md.
//! `Controls` is what the key watcher calls: a chord decides an approval, a stop halts the task.

pub mod activity;
pub mod approval;
pub mod risk;
pub mod ui;
pub mod wire;

use crate::so::exec::RESULT_SECS;
use crate::so::panel::{next_owner, Kind, Line, ReviewView};
use crate::so::rules::PlanRunner;
use crate::so::settings::HotkeyChoice;
use approval::{review_view, ChordKey, Decision, Desk, DeskUi, Grant, Why};
use std::sync::{Arc, Mutex, Weak};
use std::time::Instant;

/// What the key watcher may call (a "trait" is a list of functions a type promises to have; tests
/// plug in fakes). Real: runs on the watcher thread, never blocks, inside `catch_unwind`;
/// a `Granted` approval spawns the `so-resume` thread (`try_resume`; on `Err` or a failed spawn: `restore`).
pub trait Controls: Send + Sync {
    fn chord(&self, k: ChordKey, press_began: Instant);
    /// Esc x 2: stops what runs and drops any approval, and says "Stopped" itself when no running task will.
    fn stop(&self) -> bool;
    /// The same stop without any panel text: the spoken "stop" shows its own line. Default = `stop`.
    fn stop_quiet(&self) -> bool {
        self.stop()
    }
    /// A task (or the rest of one after an approval) just ended on this thread: a pending approval's review
    /// goes on screen now. Default: nothing.
    fn task_ended(&self) {}
    /// A task (or the rest of one after an approval) is about to run on this thread: the controls note which
    /// approval is pending now, so `task_ended` can tell an older one from one this task parked. Default: nothing.
    fn task_started(&self) {}
}

pub const FINISHING_TEXT: &str = "Finishing the last task first";
pub const EXPIRED_TEXT: &str = "That approval ran out: ask again";
const STOPPED_TEXT: &str = "Stopped";
const DENIED_TEXT: &str = "Blocked: handed back to you";
/// How long short notes stay on the panel.
const NOTE_SECS: u64 = 3;
const SKIP_SECS: u64 = 6;

/// The panel side of approvals, one owner id per write (the newest owner wins). The real one sits on
/// `TaggedPanel` (7a increment 6); tests plug in a fake.
pub trait ControlsUi: Send + Sync {
    /// The review of the pending approval, in the larger window.
    fn show_review(&self, owner: u64, view: ReviewView);
    /// Plain lines (a note, a skipped or resumed task's results).
    fn show_lines(&self, owner: u64, lines: Vec<Line>);
    /// Hide what `owner` showed after `secs`, unless something newer is on screen.
    fn hide_after(&self, owner: u64, secs: u64);
    /// Is a review the thing on screen right now? Default true (a fake without a panel).
    fn review_on_screen(&self) -> bool {
        true
    }
}

/// The real `Controls`: chords go to the `Desk`; an approval runs the rest of its task on the `so-resume`
/// thread, which exists only while that task runs.
pub struct DeskControls {
    desk: Arc<Desk>,
    runner: Arc<dyn PlanRunner>,
    /// `Executor::stop` (the task's flag, the link command, the desk).
    stop_task: Arc<dyn Fn() -> bool + Send + Sync>,
    /// "Is a task running?" (`Executor::busy`).
    busy: Arc<dyn Fn() -> bool + Send + Sync>,
    ui: Arc<dyn ControlsUi>,
    hotkey: Arc<dyn Fn() -> HotkeyChoice + Send + Sync>,
    /// The approval that was pending when the running task started (`task_started`); `None` = none, or no task
    /// has said so. `task_ended` takes it.
    pending_at_start: Mutex<Option<approval::ApprovalId>>,
    me: Weak<DeskControls>,
}

/// Tells the panel when the desk's expiry thread drops an approval. Weak, so the desk and the controls do not
/// keep each other alive.
struct ExpiryHook(Weak<DeskControls>);

impl DeskUi for ExpiryHook {
    fn expired(&self) {
        if let Some(c) = self.0.upgrade() {
            c.say(EXPIRED_TEXT, Kind::Warn, NOTE_SECS);
        }
    }
}

impl DeskControls {
    pub fn new(
        desk: Arc<Desk>,
        runner: Arc<dyn PlanRunner>,
        stop_task: Arc<dyn Fn() -> bool + Send + Sync>,
        busy: Arc<dyn Fn() -> bool + Send + Sync>,
        ui: Arc<dyn ControlsUi>,
        hotkey: Arc<dyn Fn() -> HotkeyChoice + Send + Sync>,
    ) -> Arc<Self> {
        // The desk asks the panel whether the review is really on screen before it lets a press approve.
        let on_screen = ui.clone();
        desk.set_on_screen(Arc::new(move || on_screen.review_on_screen()));
        let c = Arc::new_cyclic(|me| DeskControls { desk, runner, stop_task, busy, ui, hotkey, pending_at_start: Mutex::new(None), me: me.clone() });
        c.desk.set_ui(Arc::new(ExpiryHook(Arc::downgrade(&c))));
        c
    }

    /// Puts the pending approval's review on screen (a new owner id) and tells the desk it is visible, which
    /// starts the 700 ms re-arm. Called after a task parks, when a covered review comes back, and after a restore.
    pub fn show_pending(&self) {
        if let Some((id, parked)) = self.desk.parked() {
            self.ui.show_review(next_owner(), review_view(&parked, (self.hotkey)()));
            // Only when the write landed: a sticky warning or a newer owner drops it, and then nothing is on screen.
            if self.ui.review_on_screen() {
                self.desk.shown(id);
            } else {
                self.desk.hidden();
            }
        }
    }

    /// The panel was hidden by its owner: the desk is told the review is off screen, and a pending review comes
    /// back unless a task runs (then a later press brings it back, Q2).
    pub fn panel_hidden(&self) {
        self.desk.hidden();
        if !(self.busy)() {
            self.show_pending();
        }
    }

    fn say(&self, text: &str, kind: Kind, secs: u64) {
        let owner = next_owner();
        self.ui.show_lines(owner, vec![Line::new(text, kind)]);
        self.ui.hide_after(owner, secs);
    }

    /// A grant that could not run goes back to the desk; if it fits, the review comes back.
    fn put_back(&self, g: Grant) {
        if self.desk.restore(g) {
            self.show_pending();
        }
    }

    /// Runs the rest of the approved task on its own thread. The grant waits in a slot so a failed spawn can
    /// still take it back (the closure, and what it owns, is gone when `spawn` fails).
    fn resume(&self, g: Grant) {
        let Some(me) = self.me.upgrade() else { return self.put_back(g) };
        let slot = Arc::new(Mutex::new(Some(g)));
        let theirs = slot.clone();
        let spawned = std::thread::Builder::new().name("so-resume".into()).spawn(move || {
            let Some(g) = theirs.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
            let owner = next_owner();
            let show = |lines: Vec<Line>| me.ui.show_lines(owner, lines);
            me.task_started();
            match me.runner.resume_plan(g, &show) {
                Ok(hold) => {
                    // A second approval later in the chain: its review comes up (a newer owner, so the
                    // hide below, for this owner, is then dropped).
                    me.task_ended();
                    me.ui.hide_after(owner, hold.min(RESULT_SECS));
                }
                // Lost a race (another task started, or a stop came): put it back.
                Err(g) => me.put_back(g),
            }
        });
        if spawned.is_err() {
            let taken = slot.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(g) = taken {
                self.put_back(g);
            }
        }
    }

    fn not_run_line(not_run: usize) -> Line {
        Line::new(format!("Not run: {not_run} more step{}", if not_run == 1 { "" } else { "s" }), Kind::Info)
    }
}

impl Controls for DeskControls {
    fn chord(&self, k: ChordKey, press_began: Instant) {
        match self.desk.chord(k, press_began) {
            Decision::Granted(g) => self.resume(g),
            Decision::Skipped { not_run, line } => {
                let owner = next_owner();
                let mut lines = vec![Line::new(line, Kind::Info)];
                if not_run > 0 {
                    lines.push(Self::not_run_line(not_run));
                }
                self.ui.show_lines(owner, lines);
                self.ui.hide_after(owner, SKIP_SECS);
            }
            // The press only brings a covered review back, or says why not yet. It never approves.
            Decision::Ignored(Why::NotVisible) => {
                if (self.busy)() {
                    self.say(FINISHING_TEXT, Kind::Info, NOTE_SECS);
                } else {
                    self.show_pending();
                }
            }
            Decision::Ignored(Why::Busy) => self.say(FINISHING_TEXT, Kind::Info, NOTE_SECS),
            // `Desk::chord` already told the user through `ExpiryHook`: say it once.
            Decision::Ignored(Why::Expired) => {}
            Decision::Ignored(Why::RiskChanged) => self.say(DENIED_TEXT, Kind::Warn, NOTE_SECS),
            Decision::Ignored(Why::Held | Why::NonePending) => {}
        }
    }

    fn stop(&self) -> bool {
        let was_busy = (self.busy)();
        let had_approval = self.desk.parked().is_some();
        let stopped = self.stop_quiet();
        if stopped && had_approval && !was_busy {
            // Only an approval was dropped (shown or hidden): no running task will show "Stopped", so say it.
            self.say(STOPPED_TEXT, Kind::Info, NOTE_SECS);
        }
        stopped
    }

    fn stop_quiet(&self) -> bool {
        (self.stop_task)()
    }

    fn task_started(&self) {
        let id = self.desk.parked().map(|(id, _)| id);
        *self.pending_at_start.lock().unwrap_or_else(|e| e.into_inner()) = id;
    }

    /// The review goes on screen now only if this task parked it: an older pending approval comes back by itself
    /// when the task's own text hides, and must not cover the result before that.
    fn task_ended(&self) {
        let before = self.pending_at_start.lock().unwrap_or_else(|e| e.into_inner()).take();
        if (self.busy)() {
            return;
        }
        if let Some((now, _)) = self.desk.parked() {
            if before != Some(now) {
                self.show_pending();
            }
        }
    }
}

// `Desk::review_up` is read by tests only (and `review_view` by `show_pending`); this reference keeps it compiled
// without a dead-code warning and without an allow.
const _: () = {
    let _ = Desk::review_up;
};
