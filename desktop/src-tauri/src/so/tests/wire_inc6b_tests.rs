// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 7a increment 6 follow-up: the two builder additions. Plan: draft/step-7a-plan.md (d), (f), Q2, Q7, Q9.
//! (a) `Controls::task_ended` (`DeskControls`: `show_pending` when no task runs): after a talk's plan parks, and after
//!     a resumed task parks a later approval, the review is on the panel without needing a hide; with a task running
//!     nothing is shown (Q2).
//! (b) The sink's per-talk panel owner ids (`TalkPanel`): they come from the same global counter as the review's, so a
//!     new talk's lines show after the counter advanced; an older talk's writes are dropped; the newest talk's reply shows.
use super::brain_support::{reply, FakeBrain};
use super::exec_support::*;
use super::rules_support::{settle, wait, FakeClock, FakePanel, FakeRec, FakeRouter, FakeStopper, FakeTap, FakeTr, Log, Rig, SAMPLES};
use crate::so::brain::plan::Step;
use crate::so::hotkey::session::Mode::PushToTalk;
use crate::so::hotkey::session::TalkEvent::{Armed, Started, Stopped};
use crate::so::panel::{next_owner, Kind, Line, PanelPayload, ReviewView};
use crate::so::rules::{PlanRunner, Route};
use crate::so::safety::approval::{ChordKey, Desk, Grant, Parked};
use crate::so::safety::ui::{Later, PanelUi};
use crate::so::safety::{Controls, DeskControls};
use crate::so::settings::HotkeyChoice;
use crate::so::stt::sink::SpeechSink;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn docs_parked() -> Parked {
    let steps: Vec<Step> = vec![docs("WWII")];
    Parked { steps, at: 0, draft: Some(DRAFT.into()), cal: None, retries: 0, task: 7 }
}

// ---------- (a) over the fake controls panel ----------
/// A runner whose `resume_plan` parks a second approval (a later risky step in the chain); `busy_then` makes a
/// "task running" flag true first (another task started meanwhile).
struct ChainRunner {
    desk: Mutex<Option<Arc<Desk>>>,
    busy: Arc<AtomicBool>,
    set_busy: bool,
}
impl PlanRunner for ChainRunner {
    fn run_plan(&self, _steps: &[Step], _show: &dyn Fn(Vec<Line>)) -> u64 {
        0
    }
    fn resume_plan(&self, _g: Grant, show: &dyn Fn(Vec<Line>)) -> Result<u64, Grant> {
        show(vec![Line::new("Pasted into the new Doc", Kind::Info)]);
        if self.set_busy {
            self.busy.store(true, Ordering::SeqCst);
        }
        let desk = self.desk.lock().unwrap().clone().unwrap();
        desk.park(docs_parked());
        Ok(5)
    }
}

struct Chain {
    clock: Arc<FakeClock>,
    desk: Arc<Desk>,
    busy: Arc<AtomicBool>,
    ui: Arc<FakeUi>,
    ctl: Arc<DeskControls>,
}
fn chain(set_busy: bool) -> Chain {
    let clock = FakeClock::new();
    let busy = Arc::new(AtomicBool::new(false));
    let b2 = busy.clone();
    let desk = Desk::new(approval_cfg(), clock.clone(), FakeSwallow::new(), FakeActivity::new(), Arc::new(move || b2.load(Ordering::SeqCst)));
    let runner = Arc::new(ChainRunner { desk: Mutex::new(Some(desk.clone())), busy: busy.clone(), set_busy });
    let ui = FakeUi::new();
    let (d2, b3) = (desk.clone(), busy.clone());
    let ctl = DeskControls::new(
        desk.clone(),
        runner,
        Arc::new(move || d2.clear()),
        Arc::new(move || b3.load(Ordering::SeqCst)),
        ui.clone(),
        Arc::new(|| HotkeyChoice::Fn),
    );
    Chain { clock, desk, busy, ui, ctl }
}
impl Chain {
    fn press_enter(&self) {
        self.ctl.show_pending();
        let at = elapsed_ms(&self.clock);
        let began = self.clock.at(at + 700);
        self.clock.set(at + 750);
        self.ctl.chord(ChordKey::Enter, began);
    }
}

/// Round 4 (S2): this direct call has no `task_started` before it, so the pending approval counts as parked by
/// the task that just ended (the controls' recorded id is None). A review that was already pending before the
/// task is NOT shown at its end: see `wire_r4_tests` (sink level, ungated) and its gated `seam` module.
#[test]
fn a1_task_ended_with_a_pending_approval_and_no_task_shows_the_review_without_a_hide() {
    let c = chain(false);
    c.desk.park(docs_parked());
    assert!(c.ui.reviews().is_empty());
    c.ctl.task_ended();
    assert_eq!(c.ui.reviews().len(), 1, "the review is on screen: {:?}", c.ui.evs());
    assert!(c.desk.review_up(), "and the desk knows it is up");
    assert!(c.ui.hides().is_empty(), "no hide was needed");
}

#[test]
fn a1_task_ended_with_nothing_pending_shows_nothing() {
    let c = chain(false);
    c.ctl.task_ended();
    assert!(c.ui.evs().is_empty(), "{:?}", c.ui.evs());
}

#[test]
fn a1_task_ended_while_a_task_runs_shows_nothing_and_the_approval_stays() {
    let c = chain(false);
    let id = c.desk.park(docs_parked());
    c.busy.store(true, Ordering::SeqCst);
    c.ctl.task_ended();
    assert!(c.ui.reviews().is_empty(), "a task runs: the review waits (Q2): {:?}", c.ui.evs());
    assert!(!c.desk.review_up());
    assert_eq!(c.desk.parked().map(|p| p.0), Some(id));
}

#[test]
fn a2_a_resumed_task_that_parks_a_second_approval_shows_that_review_too_and_over_its_result_lines() {
    let c = chain(false);
    let first = c.desk.park(docs_parked());
    c.press_enter();
    wait("the 2nd review is shown", || c.ui.reviews().len() == 2);
    let (second_id, _) = c.desk.parked().expect("the chain's 2nd approval is pending");
    assert_ne!(first, second_id);
    let lines_owner = c.ui.owner_of("Pasted into the new Doc").expect("the resumed task's lines");
    let (review_owner, _) = c.ui.reviews().pop().unwrap();
    assert!(review_owner > lines_owner, "the review is newer than the result lines, so their hide cannot cover it: {review_owner} vs {lines_owner}");
    wait("the desk knows it is up", || c.desk.review_up());
}

#[test]
fn a2_a_resumed_task_that_parks_while_another_task_runs_shows_no_review() {
    let c = chain(true);
    c.desk.park(docs_parked());
    c.press_enter();
    wait("the lines reached the panel", || c.ui.has("Pasted into the new Doc"));
    wait("the 2nd approval is parked", || c.desk.parked().is_some_and(|p| p.0 > 1));
    settle();
    assert_eq!(c.ui.reviews().len(), 1, "only the first review: {:?}", c.ui.evs());
    assert!(c.busy.load(Ordering::SeqCst));
}

// ---------- (a) through the sink: a talk's plan parks ----------
struct ParkingRunner {
    desk: Arc<Desk>,
}
impl PlanRunner for ParkingRunner {
    fn run_plan(&self, _steps: &[Step], show: &dyn Fn(Vec<Line>)) -> u64 {
        show(vec![Line::new("Draft ready", Kind::Info)]);
        self.desk.park(docs_parked());
        1
    }
}
/// A sink with a runner that parks, and `DeskControls` on the sink's own tagged panel (no reshow-on-hide wired).
fn parking_sink(busy_now: bool) -> (Rig, Arc<Desk>) {
    let clock = FakeClock::new();
    let log = Arc::new(Log::default());
    let busy = Arc::new(AtomicBool::new(busy_now));
    let b2 = busy.clone();
    let desk = Desk::new(approval_cfg(), clock.clone(), FakeSwallow::new(), FakeActivity::new(), Arc::new(move || b2.load(Ordering::SeqCst)));
    let router = FakeRouter::new(log.clone(), Route::PassThrough);
    let brain = PlanBrain::new(reply(vec![Line::new("Plan", Kind::Info)], 5), vec![docs("WWII")]);
    let rec = Arc::new(FakeRec { samples: Mutex::new(Some(vec![0.1; SAMPLES])) });
    let tr = Arc::new(FakeTr { log: log.clone(), result: Mutex::new(Ok("write an essay about the war".into())), delay: Mutex::new(Duration::ZERO) });
    let panel = Arc::new(FakePanel::default());
    let sink = SpeechSink::with_runner(
        rec.clone(),
        tr.clone(),
        panel.clone(),
        clock.clone(),
        Arc::new(FakeTap),
        Arc::new(FakeStopper),
        Box::new(|| HotkeyChoice::Fn),
        router,
        brain,
        Arc::new(ParkingRunner { desk: desk.clone() }),
    );
    let later: Later = Arc::new(|_d, _f| {});
    let b3 = busy.clone();
    let d2 = desk.clone();
    let ctl = DeskControls::new(
        desk.clone(),
        Arc::new(ParkingRunner { desk: desk.clone() }),
        Arc::new(move || d2.clear()),
        Arc::new(move || b3.load(Ordering::SeqCst)),
        PanelUi::new(sink.tagged_panel(), later),
        Arc::new(|| HotkeyChoice::Fn),
    );
    let sink = sink.with_controls(ctl);
    (Rig { log, rec, tr, panel, clock, sink: Arc::new(sink) }, desk)
}
fn review_shown(rig: &Rig) -> bool {
    rig.panel.shows().iter().any(|p| p.review.is_some())
}

#[test]
fn a3_after_a_talks_plan_parks_the_review_is_on_the_panel_without_a_hide() {
    let (rig, desk) = parking_sink(false);
    rig.ptt();
    wait("the review is on the panel", || review_shown(&rig));
    assert!(rig.panel.last_payload().unwrap().review.is_some(), "the review is the last thing shown: {:?}", rig.panel.last_payload());
    assert!(desk.parked().is_some());
    wait("the desk knows it is up", || desk.review_up());
}

#[test]
fn a3_with_a_task_running_the_talk_shows_no_review() {
    let (rig, desk) = parking_sink(true);
    rig.ptt();
    rig.wait_line("Draft ready");
    wait("the approval is parked", || desk.parked().is_some());
    settle();
    assert!(!review_shown(&rig), "a task runs: the review waits: {:?}", rig.panel.shows());
}

// ---------- (b) the sink's talk owners ----------
fn brain_sink(text: &str, delay_ms: u64) -> (Rig, Arc<FakeBrain>) {
    let clock = FakeClock::new();
    let log = Arc::new(Log::default());
    let brain = FakeBrain::new(reply(vec![Line::new("BRAIN-REPLY", Kind::Info)], 1));
    *brain.delay.lock().unwrap() = Duration::from_millis(delay_ms);
    let router = FakeRouter::new(log.clone(), Route::PassThrough);
    (super::brain_support::brain_rig(clock, log, router, brain.clone(), text), brain)
}
fn review_payload() -> PanelPayload {
    PanelPayload { review: Some(ReviewView { title: "Review".into(), body: "text".into(), keys: "Fn+Enter".into() }), ..PanelPayload::new(vec![]) }
}

#[test]
fn b1_a_new_talks_listening_and_heard_lines_show_after_the_global_counter_advanced() {
    let (rig, _brain) = brain_sink("play something loud", 0);
    // The review is re-shown (and notes written) many times before the talk starts: the counter is far ahead of the talk number.
    for _ in 0..30 {
        next_owner();
    }
    rig.sink.tagged_panel().show(next_owner(), review_payload());
    rig.ev(Armed);
    rig.ev(Started(PushToTalk));
    // Round 4 (B1 planner decision): no "Listening" cue while a review is on screen, so nothing to wait for here.
    rig.ev(Stopped(PushToTalk));
    rig.wait_line("Heard: play something loud");
    rig.wait_line("BRAIN-REPLY");
}

#[test]
fn b1_each_of_several_talks_in_a_row_shows_its_lines_while_reviews_keep_advancing_the_counter() {
    let (rig, _brain) = brain_sink("play something loud", 0);
    for round in 0..3 {
        // A note, not a review: the counter advances the same way, and a review would (round 4, B1) suppress "Listening".
        rig.sink.tagged_panel().show(next_owner(), PanelPayload::new(vec![Line::new("a note", Kind::Info)]));
        let before = rig.panel.shows().len();
        rig.ev(Armed);
        rig.ev(Started(PushToTalk));
        wait("Listening shown for this talk", || rig.panel.shows().iter().skip(before).any(|p| p.lines.iter().any(|l| l.text == "Listening")));
        rig.ev(Stopped(PushToTalk));
        wait("its reply shown", || rig.panel.shows().iter().skip(before).any(|p| p.lines.iter().any(|l| l.text == "BRAIN-REPLY")));
        let _ = round;
    }
}

#[cfg(debug_assertions)]
#[test]
fn b2_an_older_talks_writes_are_dropped_when_a_newer_talk_exists_and_the_newest_reply_shows() {
    let (rig, brain) = brain_sink("unused", 250);
    rig.sink.inject_transcript("first long phrase".to_string());
    rig.wait_line("Heard: first long phrase");
    // a newer talk starts while the first one's brain still thinks
    rig.sink.inject_transcript("second long phrase".to_string());
    rig.wait_line("Heard: second long phrase");
    wait("both brain calls finished", || brain.texts().len() == 2);
    rig.wait_line("BRAIN-REPLY");
    std::thread::sleep(Duration::from_millis(450));
    let replies = rig.panel.shows().iter().filter(|p| p.lines.iter().any(|l| l.text == "BRAIN-REPLY")).count();
    assert_eq!(replies, 1, "only the newest talk's reply is shown, the older one is dropped: {:?}", rig.panel.shows());
    let last_heard = rig.panel.shows().iter().rev().find_map(|p| p.lines.iter().find(|l| l.text.starts_with("Heard:")).map(|l| l.text.clone()));
    assert_eq!(last_heard.as_deref(), Some("Heard: second long phrase"), "the reply sits under the newest talk's Heard line");
}

#[cfg(debug_assertions)]
#[test]
fn b3_a_typed_phrase_after_the_counter_advanced_still_shows() {
    let (rig, _brain) = brain_sink("unused", 0);
    for _ in 0..40 {
        next_owner();
    }
    rig.sink.tagged_panel().show(next_owner(), review_payload());
    rig.sink.inject_transcript("play blinding lights".to_string());
    rig.wait_line("Heard: play blinding lights");
    rig.wait_line("BRAIN-REPLY");
}

