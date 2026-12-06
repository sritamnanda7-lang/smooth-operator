// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 7a increment 6, the wiring half: what `exec/real.rs` (macOS only, needs an `AppHandle`) must do, tested
//! through the platform-neutral builders it will call. Plan: draft/step-7a-plan.md (d), (f), (l), (p), A9, Q7, Q9, T2;
//! review draft/step-7a-review-inc3.md S5 and -inc4.md N7.
//!
//! THIS MODULE IS GATED OFF in `tests/mod.rs` (`#[cfg(any())]`) until the builder has added the seams below, because
//! it names functions that do not exist yet and would stop the whole test crate from compiling. The tester removes
//! the gate once the stubs are in; the builder never edits tests. Seams (exact signatures, see the tester report):
//!
//! ```text
//! so/safety/wire.rs   pub struct Parts { browser, chrome, media, apps, launcher, wall, clock, sleep, writer, paster, front }   // Effects minus log + desk
//!                     pub struct Shared { pub swallow: Arc<dyn SwallowSet>, pub log: Arc<dyn Activity> }
//!                     pub fn wire(parts: Parts, shared: Shared, approval: ApprovalConfig, cfg: ExecConfig) -> (Arc<Desk>, Arc<Executor>)
//! so/safety/activity.rs  pub fn file_activity(app_data: &Path, wall: Arc<dyn WallClock>) -> Arc<FileActivity>   // `<app_data>/activity`, prune once
//!                        pub fn on_menu_with(id: &str, clear: &dyn Fn() -> bool, say: &dyn Fn(Line)) -> bool      // `on_menu` calls this
//! so/panel.rs         TaggedPanel::set_after_hide(&self, f: Arc<dyn Fn() + Send + Sync>)   // called after a hide that was applied (not a dropped stale one), `newest` released
//! so/safety/ui.rs     pub struct PanelUi;  PanelUi::new(panel: Arc<TaggedPanel>, later: Later) -> Arc<PanelUi>  (impl ControlsUi)
//!                     pub type Later = Arc<dyn Fn(Duration, Box<dyn FnOnce() + Send>) + Send + Sync>;
//!                     pub fn reshow_on_hide(panel: &Arc<TaggedPanel>, controls: &Arc<DeskControls>)
//! so/safety/mod.rs    DeskControls::panel_hidden(&self)       // desk.hidden(); if no task runs: show_pending()
//! so/stt/sink.rs      SpeechSink::tagged_panel(&self) -> Arc<TaggedPanel>   // the one panel the controls share; talk writes take a fresh next_owner()
//! ```
use super::brain_support::{brain_rig, reply, FakeBrain};
use super::exec_support::*;
use super::rules_support::{wait, FakePanel, FakeRouter, Log, Op};
use crate::so::exec::executor::Executor;
use crate::so::hotkey::{swallow_keys, swallow_set};
use crate::so::panel::{next_owner, Kind, Line, PanelPayload, ReviewView, TaggedPanel};
use crate::so::rules::Route;
use crate::so::safety::activity::{file_activity, on_menu_with, CLEAR_MENU_ID};
use crate::so::safety::approval::{ChordKey, Decision, Desk, Why};
use crate::so::safety::ui::{reshow_on_hide, Later, PanelUi};
use crate::so::safety::wire::{wire, Parts, Shared};
use crate::so::safety::{Controls, ControlsUi, DeskControls, FINISHING_TEXT};
use crate::so::settings::HotkeyChoice;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

// ---------- the parts, fakes only ----------
struct W {
    desk: Arc<Desk>,
    exec: Arc<Executor>,
    browser: Arc<FakeBrowser>,
    paster: Arc<FakePaster>,
    clock: Arc<crate::so::tests::rules_support::FakeClock>,
}
fn w_with(shared: Shared, wall: Arc<FakeWall>) -> W {
    let log = Arc::new(Log::default());
    let browser = FakeBrowser::new(log.clone());
    let clock = crate::so::tests::rules_support::FakeClock::new();
    let paster = FakePaster::new();
    let writer = FakeWriter::new();
    let parts = Parts {
        browser: browser.clone(),
        chrome: FakeChrome::new(log.clone()),
        media: Arc::new(crate::so::tests::rules_support::FakeMedia::default()),
        apps: crate::so::tests::rules_support::FakeCatalog::new(vec![]),
        launcher: Arc::new(crate::so::tests::rules_support::FakeLauncher::default()),
        wall,
        clock: clock.clone(),
        sleep: Arc::new(|_| {}),
        writer,
        paster: paster.clone(),
        front: FakeFront::new(),
    };
    let (desk, exec) = wire(parts, shared, approval_cfg(), cfg());
    W { desk, exec, browser, paster, clock }
}
fn w() -> (W, Arc<FakeSwallow>, Arc<FakeActivity>) {
    let (swallow, act) = (FakeSwallow::new(), FakeActivity::new());
    (w_with(Shared { swallow: swallow.clone(), log: act.clone() }, FakeWall::india()), swallow, act)
}
impl W {
    /// A task that parks at the Docs approval.
    fn park_docs(&self) -> u64 {
        self.browser.script(vec![]);
        let rep = self.exec.run(&[docs("WWII")]);
        assert!(rep.awaiting.is_some(), "the Docs step parks: {:?}", rep.steps);
        self.desk.parked().expect("pending").0
    }
    /// The review is on screen; the press began 700 ms later and is decided 50 ms after that.
    fn press(&self, k: ChordKey) -> Decision {
        let (id, _) = self.desk.parked().expect("pending");
        self.desk.shown(id);
        let at = elapsed_ms(&self.clock);
        let began = self.clock.at(at + 700);
        self.clock.set(at + 750);
        self.desk.chord(k, began)
    }
}

// ---------- A9 / S5 (inc 3 review): the desk's `busy` is the executor's ----------
#[test]
fn a9_a_press_while_a_task_runs_is_ignored_busy_and_the_approval_stays() {
    let (w, _, _) = w();
    let id = w.park_docs();
    w.browser.hold();
    w.browser.script(vec![ok(crate::so::link::protocol::ResultCode::Playing)]);
    let e = w.exec.clone();
    let b = std::thread::spawn(move || e.run(&[yt("Halo")]));
    wait("task B runs", || w.exec.busy() && !w.browser.reqs().is_empty());
    match w.press(ChordKey::Enter) {
        Decision::Ignored(Why::Busy) => {}
        Decision::Granted(_) => panic!("granted while a task runs: the desk's busy is not wired to Executor::busy (review inc3 S5)"),
        other => panic!("expected Ignored(Busy), got {:?}", match other { Decision::Ignored(w) => format!("Ignored({w:?})"), Decision::Skipped { .. } => "Skipped".into(), Decision::Granted(_) => unreachable!() }),
    }
    assert_eq!(w.desk.parked().map(|p| p.0), Some(id), "still pending");
    w.browser.release();
    b.join().unwrap();
    wait("the executor is free", || !w.exec.busy());
    assert!(matches!(w.press(ChordKey::Enter), Decision::Granted(_)), "free again: the same approval can be granted");
}

#[test]
fn a9_through_the_real_controls_the_panel_says_finishing_the_last_task_first() {
    let (w, _, _) = w();
    w.park_docs();
    w.browser.hold();
    w.browser.script(vec![ok(crate::so::link::protocol::ResultCode::Playing)]);
    let e = w.exec.clone();
    let b = std::thread::spawn(move || e.run(&[yt("Halo")]));
    wait("task B runs", || w.exec.busy() && !w.browser.reqs().is_empty());
    let ui = FakeUi::new();
    let (e1, e2) = (w.exec.clone(), w.exec.clone());
    let ctl = DeskControls::new(
        w.desk.clone(),
        w.exec.clone() as Arc<dyn crate::so::rules::PlanRunner>,
        Arc::new(move || e1.stop()),
        Arc::new(move || e2.busy()),
        ui.clone(),
        Arc::new(|| HotkeyChoice::Fn),
    );
    let (id, _) = w.desk.parked().unwrap();
    w.desk.shown(id);
    let at = elapsed_ms(&w.clock);
    let began = w.clock.at(at + 700);
    w.clock.set(at + 750);
    ctl.chord(ChordKey::Enter, began);
    assert!(ui.has(FINISHING_TEXT), "the panel says why nothing happened: {:?}", ui.texts());
    assert!(w.paster.pasted().is_empty(), "nothing ran");
    w.browser.release();
    b.join().unwrap();
}

// ---------- the one swallow set and the one activity log ----------
/// `SWALLOW` is process-global: alone in a child process (like H9b). The desk gets `swallow_set()` through `Shared`,
/// as `real.rs` passes it.
#[test]
fn the_desk_fills_and_empties_the_shared_swallow_set_through_the_wiring() {
    super::rules_support::run_isolated(module_path!(), "swallow_wiring_inner");
}
#[test]
#[ignore]
fn swallow_wiring_inner() {
    if !super::rules_support::in_child() {
        return;
    }
    let keys = swallow_keys();
    swallow_set().empty();
    keys.set_target(HotkeyChoice::Fn);
    let w = w_with(Shared { swallow: swallow_set(), log: FakeActivity::new() }, FakeWall::india());
    assert!(keys.entries().is_empty(), "nothing swallowed before a park");
    w.park_docs();
    assert_eq!(keys.entries().len(), 3, "Return, KeypadEnter, Escape with the hotkey: {:?}", keys.entries());
    // decide
    assert!(matches!(w.press(ChordKey::Esc), Decision::Skipped { .. }));
    assert!(keys.entries().is_empty(), "emptied after a skip");
    // stop
    w.park_docs();
    assert_eq!(keys.entries().len(), 3);
    assert!(w.exec.stop());
    assert!(keys.entries().is_empty(), "emptied by stop");
    // expiry
    w.park_docs();
    w.clock.set(elapsed_ms(&w.clock) + 601_000);
    assert!(w.desk.expire_due());
    assert!(keys.entries().is_empty(), "emptied by expiry");
}

#[test]
fn the_executor_and_the_desk_write_to_the_same_activity_log() {
    let (w, _, act) = w();
    w.park_docs();
    let evs = act.evs();
    assert!(evs.contains(&crate::so::safety::activity::Ev::TaskStart), "the executor logs to the shared log: {evs:?}");
    assert!(evs.contains(&crate::so::safety::activity::Ev::Parked), "the desk logs to the shared log: {evs:?}");
}

#[test]
fn the_activity_files_live_under_app_data_activity_and_the_startup_prune_runs_once() {
    let tmp = tempfile::tempdir().unwrap();
    let activity = tmp.path().join("activity");
    // an old file from before the window
    std::fs::create_dir_all(&activity).unwrap();
    let old = activity.join("activity-2026-01-01.jsonl");
    std::fs::write(&old, "{}\n").unwrap();
    let wall = FakeWall::india(); // 2026-11-15
    let log = file_activity(tmp.path(), wall.clone());
    let w = w_with(Shared { swallow: FakeSwallow::new(), log }, wall);
    w.park_docs();
    wait("the startup prune removed the old file", || !old.exists());
    let today = activity.join("activity-2026-11-15.jsonl");
    assert!(today.is_file(), "the task wrote today's file under <app data>/activity: {:?}", std::fs::read_dir(&activity).map(|r| r.count()));
    let text = std::fs::read_to_string(&today).unwrap();
    assert!(text.lines().count() >= 2, "executor and desk rows: {text}");
    assert!(text.lines().all(|l| l.starts_with("{\"ts\":") && l.ends_with('}')), "{text}");
    // Once: more events the same day never prune again (a file that appears later stays).
    let later_old = activity.join("activity-2026-01-02.jsonl");
    std::fs::write(&later_old, "{}\n").unwrap();
    w.desk.clear();
    w.park_docs();
    std::thread::sleep(Duration::from_millis(150));
    assert!(later_old.exists(), "the prune ran once at startup, not on every event");
}

#[test]
fn the_activity_dir_is_0700_and_the_files_0600_when_the_wiring_creates_them() {
    let tmp = tempfile::tempdir().unwrap();
    let wall = FakeWall::india();
    let w = w_with(Shared { swallow: FakeSwallow::new(), log: file_activity(tmp.path(), wall.clone()) }, wall);
    w.park_docs();
    let activity = tmp.path().join("activity");
    let today = activity.join("activity-2026-11-15.jsonl");
    assert!(today.is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&activity).unwrap().permissions().mode() & 0o777, 0o700, "dir 0700");
        assert_eq!(std::fs::metadata(&today).unwrap().permissions().mode() & 0o777, 0o600, "file 0600");
    }
}

// ---------- T2: the menu id (no AppHandle) ----------
#[test]
fn t2_the_clear_id_clears_and_says_so_every_other_id_is_ignored() {
    let said: Mutex<Vec<Line>> = Mutex::new(vec![]);
    let cleared = Mutex::new(0u32);
    let say = |l: Line| said.lock().unwrap().push(l);
    assert!(on_menu_with(CLEAR_MENU_ID, &|| { *cleared.lock().unwrap() += 1; true }, &say));
    assert_eq!(*cleared.lock().unwrap(), 1);
    assert_eq!(said.lock().unwrap().remove(0), Line::new("Activity log cleared", Kind::Info));
    assert!(on_menu_with(CLEAR_MENU_ID, &|| false, &say), "handled even when it failed");
    assert_eq!(said.lock().unwrap().remove(0), Line::new("Couldn't clear all of the activity log", Kind::Warn));
    for other in ["quit", "settings", "cancel", "version", "so_clear_activity ", "SO_CLEAR_ACTIVITY", ""] {
        assert!(!on_menu_with(other, &|| { *cleared.lock().unwrap() += 1; true }, &say), "{other:?}");
    }
    assert_eq!(*cleared.lock().unwrap(), 1, "no other id cleared anything");
    assert!(said.lock().unwrap().is_empty(), "no other id wrote to the panel");
}

// ---------- Q7 / Q9: owners on the one tagged panel ----------
struct P {
    out: Arc<FakePanel>,
    tagged: Arc<TaggedPanel>,
    ui: Arc<PanelUi>,
    ctl: Arc<DeskControls>,
    desk: Arc<Desk>,
    busy: Arc<AtomicBool>,
    clock: Arc<crate::so::tests::rules_support::FakeClock>,
    timers: Arc<Mutex<Vec<(Duration, Box<dyn FnOnce() + Send>)>>>,
}
fn p() -> P {
    let out = Arc::new(FakePanel::default());
    let tagged = Arc::new(TaggedPanel::new(out.clone()));
    let timers: Arc<Mutex<Vec<(Duration, Box<dyn FnOnce() + Send>)>>> = Arc::new(Mutex::new(vec![]));
    let t2 = timers.clone();
    let later: Later = Arc::new(move |d, f| t2.lock().unwrap().push((d, f)));
    let ui = PanelUi::new(tagged.clone(), later);
    let clock = crate::so::tests::rules_support::FakeClock::new();
    let busy = Arc::new(AtomicBool::new(false));
    let b2 = busy.clone();
    let desk = Desk::new(approval_cfg(), clock.clone(), FakeSwallow::new(), FakeActivity::new(), Arc::new(move || b2.load(Ordering::SeqCst)));
    let (d2, b3) = (desk.clone(), busy.clone());
    let ctl = DeskControls::new(
        desk.clone(),
        ScriptRunner::new(),
        Arc::new(move || d2.clear()),
        Arc::new(move || b3.load(Ordering::SeqCst)),
        ui.clone(),
        Arc::new(|| HotkeyChoice::Fn),
    );
    reshow_on_hide(&tagged, &ctl);
    P { out, tagged, ui, ctl, desk, busy, clock, timers }
}
impl P {
    fn pending(&self) -> u64 {
        self.desk.park(crate::so::safety::approval::Parked { steps: vec![docs("WWII")], at: 0, draft: Some(DRAFT.into()), cal: None, retries: 0, task: 3 })
    }
    fn last_is_review(&self) -> bool {
        matches!(self.out.ops().last(), Some(Op::Show(p)) if p.review.is_some())
    }
    fn run_timer(&self) {
        let (_, f) = self.timers.lock().unwrap().remove(0);
        // on its own thread with a deadline: a hook that deadlocks on the panel's lock must fail, not hang
        let done = Arc::new(AtomicBool::new(false));
        let d2 = done.clone();
        std::thread::spawn(move || {
            f();
            d2.store(true, Ordering::SeqCst);
        });
        wait("the hide timer returned (no deadlock on the panel lock)", || done.load(Ordering::SeqCst));
    }
}

#[test]
fn q7_a_hide_with_an_approval_pending_shows_the_review_again_with_a_newer_owner() {
    let p = p();
    p.pending();
    p.ctl.show_pending();
    assert!(p.last_is_review());
    let note = next_owner();
    p.ui.show_lines(note, vec![Line::new("Playing on YouTube", Kind::Info)]);
    assert!(!p.last_is_review(), "the note covers the review");
    p.ui.hide_after(note, 6);
    assert_eq!(p.timers.lock().unwrap()[0].0, Duration::from_secs(6));
    p.run_timer();
    assert!(p.last_is_review(), "the owner hid, an approval is pending: the review is back: {:?}", p.out.ops());
    assert!(p.desk.review_up(), "the desk knows it is on screen again (700 ms re-arm)");
}

#[test]
fn q7_a_hide_with_nothing_pending_stays_hidden() {
    let p = p();
    let o = next_owner();
    p.ui.show_lines(o, vec![Line::new("Done", Kind::Info)]);
    p.ui.hide_after(o, 3);
    p.run_timer();
    assert_eq!(p.out.ops().last(), Some(&Op::Hide));
    assert_eq!(p.out.shows().len(), 1, "no review appeared");
}

#[test]
fn q7_a_hide_while_a_task_runs_does_not_show_the_review_and_a_later_press_does() {
    let p = p();
    p.pending();
    let o = next_owner();
    p.ui.show_lines(o, vec![Line::new("Working", Kind::Info)]);
    p.ui.hide_after(o, 3);
    p.busy.store(true, Ordering::SeqCst);
    p.run_timer();
    assert_eq!(p.out.ops().last(), Some(&Op::Hide), "busy: the review waits (Q2)");
    p.busy.store(false, Ordering::SeqCst);
    let at = 1_000u64;
    p.clock.set(at);
    p.ctl.chord(ChordKey::Enter, p.clock.at(at));
    assert!(p.last_is_review(), "free: a press on the covered review brings it back");
}

#[test]
fn q7_the_newest_owner_wins_and_an_older_hide_is_dropped_without_a_reshow() {
    let p = p();
    p.pending();
    let (older, newer) = (next_owner(), next_owner());
    p.ui.show_lines(newer, vec![Line::new("newer", Kind::Info)]);
    p.ui.show_lines(older, vec![Line::new("older", Kind::Info)]);
    assert_eq!(p.out.shows().len(), 1, "the older owner's write is dropped");
    p.ui.hide_after(older, 1);
    p.run_timer();
    assert!(!p.out.ops().contains(&Op::Hide), "an older owner cannot hide a newer one");
    assert_eq!(p.out.shows().len(), 1, "and nothing is re-shown");
    // the newer owner's hide: applied, then the pending review returns
    p.ui.hide_after(newer, 1);
    p.run_timer();
    assert!(p.last_is_review());
}

#[test]
fn q7_every_resume_and_every_reshow_take_a_new_owner_id() {
    let p = p();
    p.pending();
    p.ctl.show_pending();
    p.ctl.show_pending();
    let o = next_owner();
    p.ui.show_lines(o, vec![Line::new("x", Kind::Info)]);
    p.ctl.show_pending();
    assert!(p.last_is_review(), "a re-show after a note writes under a newer id than the note, so it lands");
    assert_eq!(p.out.shows().len(), 4);
}

#[test]
fn q9_a_talks_brain_reply_still_shows_after_the_review_was_re_shown_meanwhile() {
    let log = Arc::new(Log::default());
    let clock = crate::so::tests::rules_support::FakeClock::new();
    let brain = FakeBrain::new(reply(vec![Line::new("BRAIN-REPLY", Kind::Info)], 1));
    *brain.delay.lock().unwrap() = Duration::from_millis(300);
    let router = FakeRouter::new(log.clone(), Route::PassThrough);
    let rig = brain_rig(clock, log, router, brain, "play something loud");
    rig.ptt();
    rig.wait_line(crate::so::rules::THINKING_TEXT);
    // while the brain thinks, a covered review is brought back (a newer owner than the talk's)
    let review = PanelPayload { review: Some(ReviewView { title: "Review".into(), body: "text".into(), keys: "Fn+Enter".into() }), ..PanelPayload::new(vec![]) };
    // (the global owner counter is far ahead of the sink's own small talk numbers: burn some so the test never relies on a coincidence)
    for _ in 0..50 {
        next_owner();
    }
    rig.sink.tagged_panel().show(next_owner(), review);
    rig.wait_line("BRAIN-REPLY");
    let last = rig.panel.last_payload().unwrap();
    assert!(last.lines.iter().any(|l| l.text == "BRAIN-REPLY"), "the reply the user waited for is on screen: {last:?}");
}
