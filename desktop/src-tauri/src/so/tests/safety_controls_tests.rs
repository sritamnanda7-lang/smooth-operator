// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 7a increment 3 seams: `DeskControls` (chord to the desk, `so-resume`, restore, stop, expiry note) through a
//! fake panel (`FakeUi`) and a scripted `PlanRunner` (`ScriptRunner`), plus the desk's expiry thread with an injected
//! clock. Plan: draft/step-7a-plan.md (d), (h), A3, A9, A10, A14, Q2, S3, FQ16. No real waits above 50 ms.
//!
//! Not testable (no seam): a failed `so-resume` spawn (A10, second half). `DeskControls` spawns with
//! `std::thread::Builder` directly; there is nothing to make it fail. Listed in the report.
use super::exec_support::*;
use super::rules_support::{wait, FakeClock};
use crate::so::brain::plan::Step;
use crate::so::exec::RESULT_SECS;
use crate::so::panel::Kind;
use crate::so::safety::activity::Ev;
use crate::so::safety::approval::{ApprovalConfig, ChordKey, Decision, Desk, DeskUi, Parked};
use crate::so::safety::{Controls, DeskControls, EXPIRED_TEXT, FINISHING_TEXT};
use crate::so::settings::HotkeyChoice;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const NOT_RUN_1: &str = "Not run: 1 more step";

struct C {
    clock: Arc<FakeClock>,
    desk: Arc<Desk>,
    swallow: Arc<FakeSwallow>,
    act: Arc<FakeActivity>,
    busy: Arc<AtomicBool>,
    /// What the stop callback reports for "a task is running".
    running: Arc<AtomicBool>,
    hotkey: Arc<Mutex<HotkeyChoice>>,
    ui: Arc<FakeUi>,
    runner: Arc<ScriptRunner>,
    ctl: Arc<DeskControls>,
}
fn c() -> C {
    let clock = FakeClock::new();
    let (swallow, act) = (FakeSwallow::new(), FakeActivity::new());
    let (busy, running) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let b2 = busy.clone();
    let desk = Desk::new(approval_cfg(), clock.clone(), swallow.clone(), act.clone(), Arc::new(move || b2.load(Ordering::SeqCst)));
    let (ui, runner) = (FakeUi::new(), ScriptRunner::new());
    let hotkey = Arc::new(Mutex::new(HotkeyChoice::Fn));
    let (d2, run2, b3, h2) = (desk.clone(), running.clone(), busy.clone(), hotkey.clone());
    let ctl = DeskControls::new(
        desk.clone(),
        runner.clone(),
        // `Executor::stop`: the task's flag (here: "something runs") and the desk.
        Arc::new(move || {
            let pending = d2.clear();
            run2.load(Ordering::SeqCst) || pending
        }),
        Arc::new(move || b3.load(Ordering::SeqCst)),
        ui.clone(),
        Arc::new(move || *h2.lock().unwrap()),
    );
    C { clock, desk, swallow, act, busy, running, hotkey, ui, runner, ctl }
}
fn parked(steps: Vec<Step>) -> Parked {
    Parked { steps, at: 0, draft: Some(DRAFT.to_string()), cal: None, retries: 0, task: 7 }
}
impl C {
    fn now(&self) -> u64 {
        elapsed_ms(&self.clock)
    }
    /// A press that began `arm` ms from now, decided 50 ms after that.
    fn press(&self, k: ChordKey, arm: u64) {
        let began = self.clock.at(self.now() + arm);
        self.clock.set(self.now() + arm + 50);
        self.ctl.chord(k, began);
    }
    /// The review is on screen now; the press that follows began 700 ms later.
    fn show_and_press(&self, k: ChordKey) {
        self.ctl.show_pending();
        self.press(k, 700);
    }
    fn docs_pending(&self) -> u64 {
        self.desk.park(parked(vec![docs("WWII")]))
    }
    /// Gives a spawned thread time to do something it should NOT do (50 ms at most).
    fn quiet(&self) {
        std::thread::sleep(Duration::from_millis(40));
    }
}

// ---------- Granted ----------
#[test]
fn granted_runs_resume_plan_on_the_so_resume_thread_with_the_grant_and_shows_its_lines() {
    let c = c();
    c.runner.push(Resume::Lines(vec!["Pasted into the new Doc"], 5));
    let id = c.docs_pending();
    c.show_and_press(ChordKey::Enter);
    wait("resume_plan was called", || c.runner.calls().len() == 1);
    let (gid, draft, thread) = c.runner.calls().remove(0);
    assert_eq!((gid, draft.as_deref()), (id, Some(DRAFT)), "the grant carries the approval and its draft");
    assert_eq!(thread.as_deref(), Some("so-resume"), "the rest of the task runs on its own thread, not the watcher's");
    wait("its lines reached the panel", || c.ui.has("Pasted into the new Doc"));
    // the lines go away after the hold, written under the same owner id
    wait("a hide for those lines", || c.ui.hides().iter().any(|h| Some(h.0) == c.ui.owner_of("Pasted into the new Doc")));
    let owner = c.ui.owner_of("Pasted into the new Doc").unwrap();
    assert_eq!(c.ui.hides().iter().find(|h| h.0 == owner).map(|h| h.1), Some(5), "the hold the runner gave");
    assert!(c.desk.parked().is_none() && !c.swallow.is_filled(), "approved: nothing pending, the keys are free");
}

#[test]
fn a_long_hold_from_the_runner_is_capped_at_the_result_time() {
    let c = c();
    c.runner.push(Resume::Lines(vec!["Done"], 9_999));
    c.docs_pending();
    c.show_and_press(ChordKey::Enter);
    wait("a hide", || !c.ui.hides().is_empty());
    let secs = c.ui.hides().last().unwrap().1;
    assert!(secs <= RESULT_SECS && secs > 0, "{secs}");
}

// ---------- resume_plan gives the grant back ----------
#[test]
fn a_resume_that_loses_the_race_restores_the_approval_and_the_review_comes_back_with_a_new_rearm() {
    let c = c();
    c.runner.push(Resume::Lose);
    let id = c.docs_pending();
    c.show_and_press(ChordKey::Enter);
    wait("the review is shown again", || c.ui.reviews().len() == 2);
    let revs = c.ui.reviews();
    assert!(revs[1].0 > revs[0].0, "the re-shown review has a newer owner id");
    assert_eq!(c.runner.calls().len(), 1);
    let (rid, p) = c.desk.parked().expect("pending again");
    assert_eq!((rid, p.draft.as_deref()), (id, Some(DRAFT)), "same id, same draft");
    assert!(c.swallow.is_filled(), "the keys stay swallowed");
    wait("the desk knows the review is up", || c.desk.review_up());
    // a press right after the re-show is inside the 700 ms re-arm: nothing runs
    c.press(ChordKey::Enter, 100);
    c.quiet();
    assert_eq!(c.runner.calls().len(), 1, "held");
    assert!(c.desk.parked().is_some());
    // a press 700 ms after the re-show approves again
    c.runner.push(Resume::Lines(vec!["Second try ran"], 5));
    c.ctl.show_pending();
    c.press(ChordKey::Enter, 700);
    wait("the second resume", || c.runner.calls().len() == 2);
    wait("its lines", || c.ui.has("Second try ran"));
}

// ---------- the other decisions ----------
#[test]
fn not_visible_and_the_executor_busy_says_finishing_the_last_task_first_and_keeps_the_approval() {
    let c = c();
    c.docs_pending();
    c.busy.store(true, Ordering::SeqCst);
    // never shown: the press only says why not yet
    c.press(ChordKey::Enter, 700);
    assert!(c.ui.has("Finishing the last task first"), "{:?}", c.ui.texts());
    assert_eq!(FINISHING_TEXT, "Finishing the last task first");
    assert!(c.ui.reviews().is_empty(), "no review is put over the running task");
    assert!(c.desk.parked().is_some() && c.swallow.is_filled());
    assert!(c.runner.calls().is_empty());
    assert!(c.ui.hides().iter().any(|h| Some(h.0) == c.ui.owner_of("Finishing the last task first")), "the note goes away by itself");
}

#[test]
fn not_visible_and_the_executor_free_brings_the_review_back_and_neither_key_decides() {
    for key in [ChordKey::Enter, ChordKey::Esc] {
        let c = c();
        c.docs_pending();
        c.press(key, 700);
        assert_eq!(c.ui.reviews().len(), 1, "{key:?}: the review is put back on screen");
        assert!(c.ui.texts().is_empty(), "{key:?}: no note, just the review");
        assert!(c.desk.parked().is_some() && c.desk.review_up(), "{key:?}: still pending, now visible");
        assert!(c.runner.calls().is_empty() && !c.act.evs().contains(&Ev::Skipped) && !c.act.evs().contains(&Ev::Approved));
    }
}

#[test]
fn visible_but_busy_says_finishing_stays_pending_and_a_later_press_approves() {
    let c = c();
    c.docs_pending();
    c.ctl.show_pending();
    c.busy.store(true, Ordering::SeqCst);
    c.press(ChordKey::Enter, 700);
    assert!(c.ui.has("Finishing the last task first"), "{:?}", c.ui.texts());
    assert!(c.desk.parked().is_some() && c.swallow.is_filled());
    assert!(c.runner.calls().is_empty());
    c.busy.store(false, Ordering::SeqCst);
    c.runner.push(Resume::Lines(vec!["Ran after the wait"], 5));
    c.press(ChordKey::Enter, 10);
    wait("the approval ran once the executor was free", || c.runner.calls().len() == 1);
}

#[test]
fn skip_shows_the_skipped_line_and_how_many_steps_were_not_run() {
    let c = c();
    c.desk.park(parked(vec![docs("WWII"), media(crate::so::brain::plan::MediaArg::Next), media(crate::so::brain::plan::MediaArg::Next)]));
    c.show_and_press(ChordKey::Esc);
    let texts = c.ui.texts();
    assert!(texts.iter().any(|t| t.starts_with("Skipped")), "{texts:?}");
    assert!(texts.iter().all(|t| !t.contains("needs your OK")), "{texts:?}");
    assert!(texts.contains(&"Not run: 2 more steps".to_string()), "{texts:?}");
    let owner = c.ui.owner_of("Not run: 2 more steps").unwrap();
    assert!(c.ui.hides().iter().any(|h| h.0 == owner), "the note goes away by itself");
    assert!(!c.swallow.is_filled() && c.desk.parked().is_none());
    c.quiet();
    assert!(c.runner.calls().is_empty(), "a skip runs nothing");
    assert!(c.act.evs().contains(&Ev::Skipped));
}

#[test]
fn skip_counts_one_step_in_the_singular_and_says_nothing_about_a_last_step() {
    let c1 = c();
    c1.desk.park(parked(vec![docs("WWII"), media(crate::so::brain::plan::MediaArg::Next)]));
    c1.show_and_press(ChordKey::Esc);
    assert!(c1.ui.texts().contains(&NOT_RUN_1.to_string()), "{:?}", c1.ui.texts());
    let c2 = c();
    c2.desk.park(parked(vec![docs("WWII")]));
    c2.show_and_press(ChordKey::Esc);
    assert!(c2.ui.texts().iter().any(|t| t.starts_with("Skipped")) && !c2.ui.texts().iter().any(|t| t.starts_with("Not run")), "{:?}", c2.ui.texts());
}

#[test]
fn a_press_on_an_approval_that_ran_out_says_so_and_frees_the_keys() {
    let c = c();
    c.docs_pending();
    c.ctl.show_pending();
    c.clock.set(601_000);
    c.press(ChordKey::Enter, 700);
    // Either the press finds the approval expired, or the desk's own expiry thread got there first
    // (review inc 4 SF4): in both cases the note is shown, exactly once, and the keys are free.
    wait("the ran-out note reached the panel", || c.ui.lines().iter().any(|x| x.text == EXPIRED_TEXT));
    c.quiet();
    let l = c.ui.lines();
    assert_eq!(l.iter().filter(|x| x.text == EXPIRED_TEXT).count(), 1, "shown exactly once: {l:?}");
    assert!(l.iter().any(|x| x.text == EXPIRED_TEXT && x.kind == Kind::Warn), "{l:?}");
    assert!(c.desk.parked().is_none() && !c.swallow.is_filled());
    assert!(c.act.evs().contains(&Ev::Expired));
    assert!(c.runner.calls().is_empty());
}

#[test]
fn a_risk_that_changed_tells_the_user_and_runs_nothing() {
    let c = c();
    // a parked step whose recomputed risk is Safe (forged or corrupted park)
    c.desk.park(parked(vec![yt("a b")]));
    c.show_and_press(ChordKey::Enter);
    assert!(c.ui.lines().iter().any(|l| l.kind == Kind::Warn && !l.text.is_empty()), "the user is told: {:?}", c.ui.lines());
    assert!(c.act.evs().contains(&Ev::Denied) && !c.act.evs().contains(&Ev::Approved));
    assert!(c.desk.parked().is_none() && !c.swallow.is_filled());
    c.quiet();
    assert!(c.runner.calls().is_empty());
}

#[test]
fn held_and_nothing_pending_presses_make_no_panel_noise() {
    let c = c();
    c.press(ChordKey::Enter, 700); // nothing pending
    assert!(c.ui.evs().is_empty());
    c.docs_pending();
    c.ctl.show_pending();
    let before = c.ui.evs().len();
    c.press(ChordKey::Enter, 300); // inside the 700 ms re-arm
    assert_eq!(c.ui.evs().len(), before, "held: nothing written");
    assert!(c.desk.parked().is_some());
}

// ---------- show_pending ----------
#[test]
fn show_pending_with_nothing_pending_writes_nothing_and_with_one_marks_it_visible() {
    let c = c();
    c.ctl.show_pending();
    assert!(c.ui.evs().is_empty());
    c.docs_pending();
    assert!(!c.desk.review_up());
    c.ctl.show_pending();
    assert_eq!(c.ui.reviews().len(), 1);
    assert!(c.desk.review_up());
}

#[test]
fn the_review_uses_the_hotkey_that_is_current_when_it_is_shown() {
    let c = c();
    c.docs_pending();
    c.ctl.show_pending();
    *c.hotkey.lock().unwrap() = HotkeyChoice::RightCmd;
    c.ctl.show_pending();
    let revs = c.ui.reviews();
    assert!(revs[0].1.keys.contains("Fn") && !revs[0].1.keys.contains("Right Cmd"), "{:?}", revs[0].1.keys);
    assert!(revs[1].1.keys.contains("Right Cmd") && !revs[1].1.keys.contains("Fn"), "{:?}", revs[1].1.keys);
}

// ---------- stop ----------
#[test]
fn stop_with_the_review_on_screen_drops_the_approval_and_says_stopped_as_the_newest_write() {
    let c = c();
    c.docs_pending();
    c.ctl.show_pending();
    assert!(c.ctl.stop());
    assert!(c.desk.parked().is_none() && !c.swallow.is_filled());
    assert!(c.ui.has("Stopped"), "{:?}", c.ui.texts());
    let review_owner = c.ui.reviews()[0].0;
    let stopped_owner = c.ui.owner_of("Stopped").unwrap();
    assert!(stopped_owner > review_owner, "the note replaces the review on the panel");
    assert!(c.ui.hides().iter().any(|h| h.0 == stopped_owner && h.1 > 0 && h.1 <= RESULT_SECS), "and goes away by itself");
    assert!(c.act.evs().contains(&Ev::Stopped));
}

#[test]
fn stop_with_nothing_pending_or_running_returns_false_and_writes_nothing() {
    let c = c();
    assert!(!c.ctl.stop());
    assert!(c.ui.evs().is_empty());
}

#[test]
fn stop_of_a_running_task_with_no_review_is_true_and_the_task_says_stopped_not_the_controls() {
    let c = c();
    c.running.store(true, Ordering::SeqCst);
    assert!(c.ctl.stop());
    assert!(!c.ui.has("Stopped"), "the running task writes its own Stopped line: {:?}", c.ui.texts());
}

#[test]
fn stop_with_a_covered_review_still_drops_the_approval() {
    let c = c();
    c.docs_pending(); // pending, never shown (another task's lines are on screen)
    assert!(c.ctl.stop());
    assert!(c.desk.parked().is_none() && !c.swallow.is_filled());
}

// ---------- the expiry note (ExpiryHook) ----------
#[test]
fn when_the_desk_expires_an_approval_the_panel_is_told_with_a_warning() {
    let c = c();
    c.docs_pending();
    c.ctl.show_pending();
    assert!(!c.desk.expire_due(), "not due yet");
    assert!(c.ui.texts().is_empty());
    c.clock.set(600_001);
    assert!(c.desk.expire_due());
    let l = c.ui.lines();
    assert!(l.iter().any(|x| x.text == EXPIRED_TEXT && x.kind == Kind::Warn), "{l:?}");
    let owner = c.ui.owner_of(EXPIRED_TEXT).unwrap();
    assert!(c.ui.hides().iter().any(|h| h.0 == owner), "the note goes away by itself");
    assert!(c.ui.reviews()[0].0 < owner, "newer than the review it replaces");
    assert!(!c.swallow.is_filled() && c.desk.parked().is_none());
}

// ---------- the expiry thread (injected clock, short ttl) ----------
fn quick() -> ApprovalConfig {
    ApprovalConfig { arm_delay: Duration::from_millis(1), ttl: Duration::from_millis(20) }
}
#[derive(Default)]
struct CountUi(AtomicUsize);
impl DeskUi for CountUi {
    fn expired(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}
struct Q {
    desk: Arc<Desk>,
    clock: Arc<FakeClock>,
    swallow: Arc<FakeSwallow>,
    act: Arc<FakeActivity>,
    told: Arc<CountUi>,
}
fn q() -> Q {
    let (clock, swallow, act) = (FakeClock::new(), FakeSwallow::new(), FakeActivity::new());
    let desk = Desk::new(quick(), clock.clone(), swallow.clone(), act.clone(), Arc::new(|| false));
    let told = Arc::new(CountUi::default());
    desk.set_ui(told.clone());
    Q { desk, clock, swallow, act, told }
}
impl Q {
    fn told(&self) -> usize {
        self.told.0.load(Ordering::SeqCst)
    }
}

#[test]
fn the_expiry_thread_expires_a_pending_approval_on_its_own_and_a_later_park_starts_a_new_one() {
    let q = q();
    q.desk.park(Parked { steps: vec![docs("a")], at: 0, draft: Some("x".into()), cal: None, retries: 0, task: 1 });
    assert!(q.swallow.is_filled());
    // no call into the desk from here on: only the injected clock moves
    q.clock.set(25);
    wait("the thread expired it", || q.told() == 1);
    assert!(q.desk.parked().is_none() && !q.swallow.is_filled(), "the set is emptied by the thread");
    assert!(q.act.evs().contains(&Ev::Expired));
    std::thread::sleep(Duration::from_millis(10)); // the thread has nothing left to wait for
    q.desk.park(Parked { steps: vec![docs("b")], at: 0, draft: Some("y".into()), cal: None, retries: 0, task: 2 });
    q.clock.set(50);
    wait("a new thread expired the second approval", || q.told() == 2);
    assert!(!q.swallow.is_filled());
}

#[test]
fn restore_after_the_thread_ended_starts_it_again_so_the_restored_approval_still_expires() {
    let q = q();
    let id = q.desk.park(Parked { steps: vec![docs("a")], at: 0, draft: Some("x".into()), cal: None, retries: 0, task: 1 });
    q.desk.shown(id);
    let began = q.clock.at(1);
    q.clock.set(2);
    let Decision::Granted(g) = q.desk.chord(ChordKey::Enter, began) else { panic!("expected Granted") };
    // nothing is pending, so the thread ends (its sleep is 20 ms at most)
    std::thread::sleep(Duration::from_millis(40));
    assert!(q.desk.restore(g), "same epoch, not expired");
    assert!(q.swallow.is_filled());
    assert_eq!(q.told(), 0);
    q.clock.set(25); // past the original expiry; no further desk call
    wait("the restarted thread expired the restored approval", || q.told() == 1);
    assert!(!q.swallow.is_filled() && q.desk.parked().is_none());
}
