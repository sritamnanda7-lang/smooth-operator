// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 7a fix round 4 (review draft/step-7a-review-inc6.md): B1 a covered review can never be approved, S1 the
//! runner path of Q9, S2 `task_ended` only for a review this task parked. Everything goes through the real seams:
//! `DeskControls` + `PanelUi` + `reshow_on_hide` over the sink's own `TaggedPanel` over a `PanelOut` fake that can be
//! made sticky. Orchestrator decision (B1): the "Listening" cue is not shown while a review is on screen.
//!
//! The `seam` module at the bottom tests the tray `say_via` path and `task_started` (un-gated after round 4).
//!
//! Seams the tests below rely on and the builder must provide (behaviour only, no new names are called here):
//!  * a "review on screen" flag at the panel choke point, readable by `Desk::chord` before its lock (like `busy`):
//!    set by a show that carries a review, cleared by any other show, by an applied hide, and false while sticky;
//!  * `DeskControls::show_pending` marks the desk "shown" only when the write landed (not dropped as stale/sticky).
use super::brain_support::{reply, FakeBrain};
use super::exec_support::*;
use super::rules_support::{settle, wait, FakeClock, FakePanel, FakeRec, FakeRouter, FakeStopper, FakeTap, FakeTr, Log, Op, SAMPLES};
use crate::so::brain::plan::Step;
use crate::so::hotkey::session::Mode::PushToTalk;
use crate::so::hotkey::session::TalkEvent::{Armed, Started, Stopped};
use crate::so::hotkey::watcher::TalkSink;
use crate::so::panel::{next_owner, Kind, Line, PanelOut, PanelPayload, ReviewView, TaggedPanel};
use crate::so::rules::{PlanRunner, Route, SlowRouter, TranscriptRouter, THINKING_TEXT};
use crate::so::safety::approval::{ChordKey, Decision, Desk, Parked, Why};
use crate::so::safety::ui::{reshow_on_hide, KeyCheckedUi, Later, PanelUi};
use crate::so::safety::{Controls, DeskControls};
use crate::so::settings::HotkeyChoice;
use crate::so::stt::sink::SpeechSink;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Timers = Arc<Mutex<Vec<(Duration, Box<dyn FnOnce() + Send>)>>>;

/// A `PanelOut` over `FakePanel` that can be made sticky, like the real panel after a watcher warning.
struct StickyPanel {
    inner: Arc<FakePanel>,
    sticky: AtomicBool,
}
impl StickyPanel {
    fn new() -> Arc<Self> {
        Arc::new(StickyPanel { inner: Arc::new(FakePanel::default()), sticky: AtomicBool::new(false) })
    }
}
impl PanelOut for StickyPanel {
    fn show(&self, p: PanelPayload) {
        self.inner.show(p);
    }
    fn hide(&self) {
        self.inner.hide();
    }
    fn review_shown(&self) -> bool {
        self.inner.review_shown()
    }
    fn set_sticky(&self, on: bool) {
        self.sticky.store(on, Ordering::SeqCst);
    }
    fn sticky(&self) -> bool {
        self.sticky.load(Ordering::SeqCst)
    }
}

fn review_payload() -> PanelPayload {
    PanelPayload { review: Some(ReviewView { title: "Review".into(), body: "text".into(), keys: "Fn+Enter".into() }), ..PanelPayload::new(vec![]) }
}
fn parked() -> Parked {
    Parked { steps: vec![docs("WWII")], at: 0, draft: Some(DRAFT.into()), cal: None, retries: 0, task: 3 }
}
fn label(d: &Decision) -> String {
    match d {
        Decision::Granted(_) => "Granted".into(),
        Decision::Skipped { .. } => "Skipped".into(),
        Decision::Ignored(w) => format!("Ignored({w:?})"),
    }
}

/// The desk, the controls and the panel side, on a given `TaggedPanel`.
struct R {
    raw: Arc<StickyPanel>,
    fake: Arc<FakePanel>,
    ui: Arc<PanelUi>,
    ctl: Arc<DeskControls>,
    desk: Arc<Desk>,
    runner: Arc<ScriptRunner>,
    busy: Arc<AtomicBool>,
    clock: Arc<FakeClock>,
    timers: Timers,
}
impl R {
    fn new() -> R {
        let raw = StickyPanel::new();
        let tagged = Arc::new(TaggedPanel::new(raw.clone()));
        R::on(raw, tagged)
    }
    fn on(raw: Arc<StickyPanel>, tagged: Arc<TaggedPanel>) -> R {
        let timers: Timers = Arc::new(Mutex::new(vec![]));
        let t2 = timers.clone();
        let later: Later = Arc::new(move |d, f| t2.lock().unwrap().push((d, f)));
        let ui = PanelUi::new(tagged.clone(), later);
        let clock = FakeClock::new();
        let busy = Arc::new(AtomicBool::new(false));
        let b2 = busy.clone();
        let desk = Desk::new(approval_cfg(), clock.clone(), FakeSwallow::new(), FakeActivity::new(), Arc::new(move || b2.load(Ordering::SeqCst)));
        let runner = ScriptRunner::new();
        let (d2, b3) = (desk.clone(), busy.clone());
        let ctl = DeskControls::new(
            desk.clone(),
            runner.clone(),
            Arc::new(move || d2.clear()),
            Arc::new(move || b3.load(Ordering::SeqCst)),
            ui.clone(),
            Arc::new(|| HotkeyChoice::Fn),
        );
        reshow_on_hide(&tagged, &ctl);
        R { fake: raw.inner.clone(), raw, ui, ctl, desk, runner, busy, clock, timers }
    }
    /// An approval is pending and its review is on screen (a task parked, `show_pending`).
    fn review_up(&self) -> u64 {
        let id = self.desk.park(parked());
        self.ctl.show_pending();
        assert!(self.last_is_review(), "the review is on screen: {:?}", self.fake.ops());
        id
    }
    fn last_is_review(&self) -> bool {
        matches!(self.fake.ops().last(), Some(Op::Show(p)) if p.review.is_some())
    }
    fn review_shows(&self) -> usize {
        self.fake.shows().iter().filter(|p| p.review.is_some()).count()
    }
    /// A press that began long after the last show (> 700 ms), decided right after.
    fn press_at(&self) -> std::time::Instant {
        let at = elapsed_ms(&self.clock);
        self.clock.set(at + 1500);
        self.clock.at(at + 1400)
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
    /// B1 (a): the review is covered. Enter > 700 ms later is `Ignored(NotVisible)`, nothing runs, the approval
    /// stays, and the same press brings the review back (a press that does not approve).
    fn enter_must_not_approve(&self, what: &str) {
        let d = self.desk.chord(ChordKey::Enter, self.press_at());
        assert!(
            matches!(d, Decision::Ignored(Why::NotVisible)),
            "{what}: the review is covered, so Enter must be Ignored(NotVisible); the desk said {}",
            label(&d)
        );
        assert!(self.desk.parked().is_some(), "{what}: the approval stays pending");
        let before = self.review_shows();
        self.ctl.chord(ChordKey::Enter, self.press_at());
        settle();
        assert!(self.runner.calls().is_empty(), "{what}: nothing ran");
        assert!(self.review_shows() > before && self.last_is_review(), "{what}: the review is shown again: {:?}", self.fake.ops());
        assert!(self.desk.review_up(), "{what}: and the desk knows it is up");
        assert!(self.desk.parked().is_some(), "{what}: still pending");
    }
}

// ---------- a sink on the same tagged panel ----------
fn rec_tr(text: &str) -> (Arc<FakeRec>, Arc<FakeTr>) {
    (
        Arc::new(FakeRec { samples: Mutex::new(Some(vec![0.1; SAMPLES])) }),
        Arc::new(FakeTr { log: Arc::new(Log::default()), result: Mutex::new(Ok(text.into())), delay: Mutex::new(Duration::ZERO) }),
    )
}
fn sink_router(raw: Arc<StickyPanel>, router: Arc<dyn TranscriptRouter>, text: &str) -> SpeechSink {
    let (rec, tr) = rec_tr(text);
    SpeechSink::with_router(rec, tr, raw, FakeClock::new(), Arc::new(FakeTap), Arc::new(FakeStopper), Box::new(|| HotkeyChoice::Fn), router)
}
fn sink_brain(raw: Arc<StickyPanel>, brain: Arc<dyn SlowRouter>, text: &str) -> SpeechSink {
    let (rec, tr) = rec_tr(text);
    let router = FakeRouter::new(Arc::new(Log::default()), Route::PassThrough);
    SpeechSink::with_brain(rec, tr, raw, FakeClock::new(), Arc::new(FakeTap), Arc::new(FakeStopper), Box::new(|| HotkeyChoice::Fn), router, brain)
}
fn sink_runner(raw: Arc<StickyPanel>, brain: Arc<dyn SlowRouter>, runner: Arc<dyn PlanRunner>, text: &str) -> SpeechSink {
    let (rec, tr) = rec_tr(text);
    let router = FakeRouter::new(Arc::new(Log::default()), Route::PassThrough);
    SpeechSink::with_runner(rec, tr, raw, FakeClock::new(), Arc::new(FakeTap), Arc::new(FakeStopper), Box::new(|| HotkeyChoice::Fn), router, brain, runner)
}
fn ptt(sink: &SpeechSink) {
    sink.on_event(Armed);
    sink.on_event(Started(PushToTalk));
    sink.on_event(Stopped(PushToTalk));
}
fn shown_line(raw: &StickyPanel, text: &str) -> bool {
    raw.inner.all_line_texts().iter().any(|t| t == text)
}
fn wait_line(raw: &Arc<StickyPanel>, text: &str) {
    let (raw, t) = (raw.clone(), text.to_string());
    wait(&format!("panel line {text:?}"), move || shown_line(&raw, &t));
}

// =============================== B1 (a): a newer show covers the review ===============================
#[test]
fn b1a_a_talks_thinking_line_covers_the_review_and_enter_does_not_approve() {
    let raw = StickyPanel::new();
    let brain = FakeBrain::new(reply(vec![Line::new("BRAIN-REPLY", Kind::Info)], 3));
    *brain.delay.lock().unwrap() = Duration::from_millis(600);
    let sink = sink_brain(raw.clone(), brain, "play something loud");
    let r = R::on(raw.clone(), sink.tagged_panel());
    r.review_up();
    ptt(&sink);
    wait_line(&raw, THINKING_TEXT);
    r.enter_must_not_approve("Heard/Thinking over the review");
}

#[test]
fn b1a_a_talks_brain_reply_with_no_steps_covers_the_review_and_enter_does_not_approve() {
    let raw = StickyPanel::new();
    let brain = FakeBrain::new(reply(vec![Line::new("BRAIN-REPLY", Kind::Info)], 3));
    let sink = sink_brain(raw.clone(), brain, "play something loud");
    let r = R::on(raw.clone(), sink.tagged_panel());
    r.review_up();
    ptt(&sink);
    wait_line(&raw, "BRAIN-REPLY");
    r.enter_must_not_approve("a reply over the review");
}

#[test]
fn b1a_a_fast_rule_result_covers_the_review_and_enter_does_not_approve() {
    let raw = StickyPanel::new();
    let router = FakeRouter::new(Arc::new(Log::default()), Route::Handled(vec![Line::new("Paused", Kind::Info)]));
    let sink = sink_router(raw.clone(), router, "pause");
    let r = R::on(raw.clone(), sink.tagged_panel());
    r.review_up();
    ptt(&sink);
    wait_line(&raw, "Paused");
    r.enter_must_not_approve("a fast-rule result over the review");
}

#[test]
fn b1a_finishing_the_last_task_first_covers_the_review_and_the_next_enter_does_not_approve() {
    let r = R::new();
    r.review_up();
    r.busy.store(true, Ordering::SeqCst);
    r.ctl.chord(ChordKey::Enter, r.press_at());
    assert!(r.fake.all_line_texts().iter().any(|t| t == crate::so::safety::FINISHING_TEXT), "{:?}", r.fake.ops());
    assert!(!r.last_is_review(), "the note covers the review");
    r.busy.store(false, Ordering::SeqCst);
    r.enter_must_not_approve("the Finishing note over the review");
}

/// A note (skip, expiry) and a newer approval: the note's own hide arrives later and is dropped (it is older),
/// and the newer review stays on screen, so it is still approvable. Guards the flag against a dropped hide.
fn newer_review_survives_an_older_notes_hide(make_note: &dyn Fn(&R)) {
    let r = R::new();
    r.review_up();
    make_note(&r);
    assert!(!r.last_is_review(), "the note is on screen");
    r.desk.park(parked());
    r.ctl.show_pending();
    assert!(r.last_is_review());
    r.run_timer(); // the note's hide: older than the review, dropped
    assert!(r.last_is_review(), "the older hide changed nothing: {:?}", r.fake.ops());
    let d = r.desk.chord(ChordKey::Enter, r.press_at());
    assert!(matches!(d, Decision::Granted(_)), "the review is on screen, so Enter approves; the desk said {}", label(&d));
}
#[test]
fn b1a_after_a_skip_note_a_newer_review_stays_approvable_when_the_notes_hide_is_dropped() {
    newer_review_survives_an_older_notes_hide(&|r| {
        let d = r.desk.chord(ChordKey::Esc, r.press_at());
        let Decision::Skipped { line, .. } = d else { panic!("{}", label(&d)) };
        let owner = next_owner();
        crate::so::safety::ControlsUi::show_lines(&*r.ui, owner, vec![Line::new(line, Kind::Info)]);
        crate::so::safety::ControlsUi::hide_after(&*r.ui, owner, 6);
    });
}
#[test]
fn b1a_after_an_expiry_note_a_newer_review_stays_approvable_when_the_notes_hide_is_dropped() {
    newer_review_survives_an_older_notes_hide(&|r| {
        r.clock.set(elapsed_ms(&r.clock) + 601_000);
        // The desk's own "so-approval" thread reads the same fake clock, so it may expire the approval first (it wakes on
        // the park nudge). Either caller expires it exactly once; only the winner says the note, so wait for it.
        let _ = r.desk.expire_due();
        wait("the expiry note", || r.fake.all_line_texts().iter().any(|t| t == crate::so::safety::EXPIRED_TEXT));
        assert!(r.desk.parked().is_none(), "expired: {:?}", r.fake.ops());
        // `ExpiryHook` says the note through the controls' ui; its hide timer is the first one queued.
        wait("the note's hide timer", || !r.timers.lock().unwrap().is_empty());
    });
}

// =============================== B1 (b): the tray text goes through the tagged panel ===============================
/// What the tray handler must do: its text under a fresh owner on the shared tagged panel, hidden by that owner.
fn tray_text(r: &R, text: &str) {
    let owner = next_owner();
    crate::so::safety::ControlsUi::show_lines(&*r.ui, owner, vec![Line::new(text, Kind::Info)]);
    crate::so::safety::ControlsUi::hide_after(&*r.ui, owner, 3);
}
#[test]
fn b1b_a_press_during_the_cleared_text_does_not_approve_and_after_it_hides_the_review_is_back() {
    let r = R::new();
    r.review_up();
    tray_text(&r, "Activity log cleared");
    assert!(!r.last_is_review());
    let d = r.desk.chord(ChordKey::Enter, r.press_at());
    assert!(matches!(d, Decision::Ignored(Why::NotVisible)), "the cleared text covers the review; the desk said {}", label(&d));
    assert!(r.desk.parked().is_some());
    r.run_timer(); // the cleared text hides
    assert_eq!(r.fake.ops().iter().filter(|o| **o == Op::Hide).count(), 1, "the text was hidden: {:?}", r.fake.ops());
    assert!(r.last_is_review(), "and the review is back: {:?}", r.fake.ops());
    assert!(r.desk.review_up());
    let d = r.desk.chord(ChordKey::Enter, r.press_at());
    assert!(matches!(d, Decision::Granted(_)), "the review is on screen again; the desk said {}", label(&d));
}
#[test]
fn b1b_a_press_during_the_cleared_text_brings_the_review_back_at_once_without_approving() {
    let r = R::new();
    r.review_up();
    tray_text(&r, "Couldn't clear all of the activity log");
    r.enter_must_not_approve("the tray text over the review");
}

// =============================== B1 (c): a sticky panel ===============================
#[test]
fn b1c_with_a_sticky_warning_show_pending_does_not_mark_the_review_shown_and_enter_is_not_visible() {
    let r = R::new();
    r.desk.park(parked());
    r.raw.set_sticky(true);
    r.ctl.show_pending();
    assert_eq!(r.review_shows(), 0, "the sticky panel dropped the write: {:?}", r.fake.ops());
    assert!(!r.desk.review_up(), "the desk must not think the dropped review is on screen");
    let d = r.desk.chord(ChordKey::Enter, r.press_at());
    assert!(matches!(d, Decision::Ignored(Why::NotVisible)), "nothing is on screen; the desk said {}", label(&d));
    r.ctl.chord(ChordKey::Enter, r.press_at());
    settle();
    assert!(r.runner.calls().is_empty(), "nothing ran");
    assert!(r.desk.parked().is_some());
    assert!(!r.desk.review_up(), "still not on screen: every re-show is dropped while sticky");
}
#[test]
fn b1c_a_watcher_warning_over_a_visible_review_makes_enter_not_visible() {
    let r = R::new();
    r.review_up();
    // as the watcher does: sticky first, then its own write on the raw panel
    r.raw.set_sticky(true);
    r.raw.show(PanelPayload::new(vec![Line::new("Key watcher stopped", Kind::Warn)]));
    let d = r.desk.chord(ChordKey::Enter, r.press_at());
    assert!(matches!(d, Decision::Ignored(Why::NotVisible)), "the warning covers the review; the desk said {}", label(&d));
    r.ctl.chord(ChordKey::Enter, r.press_at());
    settle();
    assert!(r.runner.calls().is_empty(), "nothing ran");
    assert!(r.desk.parked().is_some());
    assert!(!r.desk.review_up(), "the re-show was dropped (sticky): the desk is not told it is up");
}

// =============================== round 5: B1r raw panel writes ===============================
#[test]
fn b1r_a_raw_warning_then_a_watcher_restart_leaves_enter_not_visible_and_the_review_comes_back() {
    let r = R::new();
    r.review_up();
    // the watcher: sticky, its own write straight to PanelOut (bypassing TaggedPanel), then a restart unsticks
    r.raw.set_sticky(true);
    r.raw.show(PanelPayload::new(vec![Line::new("Key watcher stopped", Kind::Warn)]));
    r.raw.set_sticky(false);
    // > 700 ms after the original show: the warning, not the review, is on screen
    r.enter_must_not_approve("a raw warning, then the watcher restarted");
}
#[test]
fn b1r_a_raw_start_failed_warning_over_a_visible_review_does_not_let_enter_approve() {
    let r = R::new();
    r.review_up();
    // as hotkey/mod.rs does: a Warn written straight to the panel, not sticky
    r.raw.show(PanelPayload::new(vec![Line::new("Hotkey could not start", Kind::Warn)]));
    r.enter_must_not_approve("a raw start-failed warning");
}

// =============================== round 5: S1 KeyCheckedUi forwarding ===============================
#[test]
fn s1_key_checked_ui_over_a_panel_ui_whose_review_was_covered_says_the_review_is_not_on_screen() {
    let r = R::new();
    let wrapped = KeyCheckedUi { inner: r.ui.clone(), incomplete: Arc::new(|| false) };
    assert!(!crate::so::safety::ControlsUi::review_on_screen(&wrapped), "nothing shown yet");
    r.review_up();
    assert!(crate::so::safety::ControlsUi::review_on_screen(&wrapped), "the review is on screen");
    crate::so::safety::ControlsUi::show_lines(&*r.ui, next_owner(), vec![Line::new("a note", Kind::Info)]);
    assert!(!crate::so::safety::ControlsUi::review_on_screen(&wrapped), "a newer note covers it: the wrapper must forward false");
}

// =============================== B1 (d): the Listening cue ===============================
#[test]
fn b1d_the_listening_cue_does_not_replace_a_visible_review_and_hold_then_enter_approves() {
    let raw = StickyPanel::new();
    let brain = FakeBrain::new(reply(vec![Line::new("BRAIN-REPLY", Kind::Info)], 3));
    let sink = sink_brain(raw.clone(), brain, "play something loud");
    let r = R::on(raw.clone(), sink.tagged_panel());
    r.review_up();
    sink.on_event(Armed);
    sink.on_event(Started(PushToTalk));
    settle();
    assert!(!shown_line(&raw, "Listening"), "no Listening cue over a review: {:?}", raw.inner.ops());
    assert!(r.last_is_review(), "the review is still the last thing on screen: {:?}", raw.inner.ops());
    assert!(r.desk.review_up());
    // hold, then Enter (> 700 ms after the review was shown, no task running): approves
    r.ctl.chord(ChordKey::Enter, r.press_at());
    wait("the approval ran", || !r.runner.calls().is_empty());
    sink.on_event(Stopped(PushToTalk)); // ends the talk's timer thread
}
#[test]
fn b1d_without_a_review_the_listening_cue_still_shows() {
    let raw = StickyPanel::new();
    let brain = FakeBrain::new(reply(vec![Line::new("BRAIN-REPLY", Kind::Info)], 3));
    let sink = sink_brain(raw.clone(), brain, "play something loud");
    let r = R::on(raw.clone(), sink.tagged_panel());
    // a pending approval whose review is covered by a note: nothing review-like is on screen
    r.desk.park(parked());
    let owner = next_owner();
    crate::so::safety::ControlsUi::show_lines(&*r.ui, owner, vec![Line::new("a note", Kind::Info)]);
    sink.on_event(Armed);
    sink.on_event(Started(PushToTalk));
    wait_line(&raw, "Listening");
    sink.on_event(Stopped(PushToTalk));
}

// =============================== S1: the runner path of Q9 ===============================
fn runner_talk_after_a_cover(cover: &dyn Fn(&Arc<TaggedPanel>)) {
    let raw = StickyPanel::new();
    let brain = PlanBrain::new(reply(vec![Line::new("Plan", Kind::Info)], 3), vec![yt("Halo")]);
    *brain.delay.lock().unwrap() = Duration::from_millis(500);
    let runner = FakeRunner::new(vec![vec![Line::new("Opening YouTube", Kind::Info)], vec![Line::new("Playing Halo", Kind::Info)]], 1);
    let sink = sink_runner(raw.clone(), brain, runner.clone(), "play halo on youtube");
    let tagged = sink.tagged_panel();
    ptt(&sink);
    wait_line(&raw, THINKING_TEXT);
    // while the brain thinks, a review is re-shown / a note is written: a newer owner than the talk's
    for _ in 0..50 {
        next_owner();
    }
    cover(&tagged);
    wait("the task ran", || !runner.calls().is_empty());
    wait_line(&raw, "Opening YouTube");
    wait_line(&raw, "Playing Halo");
    let last = raw.inner.last_payload().unwrap();
    assert!(last.lines.iter().any(|l| l.text == "Playing Halo"), "the result is what is on screen: {last:?}");
    assert!(last.lines.first().is_some_and(|l| l.text.starts_with("Heard:")), "under the Heard line: {last:?}");
    wait("the final hide applies", || raw.inner.ops().last() == Some(&Op::Hide));
}
#[test]
fn s1_q9_a_task_after_a_review_was_re_shown_while_the_brain_thought_still_shows_its_progress_result_and_hide() {
    runner_talk_after_a_cover(&|t| t.show(next_owner(), review_payload()));
}
#[test]
fn s1_q9_a_task_after_an_expiry_note_took_a_newer_owner_still_shows_its_progress_result_and_hide() {
    runner_talk_after_a_cover(&|t| t.show(next_owner(), PanelPayload::new(vec![Line::new("That approval ran out: ask again", Kind::Warn)])));
}

// =============================== S2: task_ended only for a review this task parked ===============================
struct ParkingRunner {
    desk: Mutex<Option<Arc<Desk>>>,
    hold: u64,
}
impl PlanRunner for ParkingRunner {
    fn run_plan(&self, _steps: &[Step], show: &dyn Fn(Vec<Line>)) -> u64 {
        show(vec![Line::new("Draft ready", Kind::Info)]);
        let desk = self.desk.lock().unwrap().clone().unwrap();
        desk.park(parked());
        self.hold
    }
}

#[test]
fn s2_a_task_that_ends_without_parking_keeps_its_result_on_screen_and_the_older_review_returns_on_hide() {
    let raw = StickyPanel::new();
    let brain = PlanBrain::new(reply(vec![Line::new("Plan", Kind::Info)], 3), vec![yt("Halo")]);
    let runner = FakeRunner::new(vec![vec![Line::new("Playing Halo", Kind::Info)]], 1);
    let sink = sink_runner(raw.clone(), brain, runner.clone(), "play halo on youtube");
    let r = R::on(raw.clone(), sink.tagged_panel());
    let first = r.review_up(); // the older approval, on screen before the talk
    let sink = Arc::new(sink.with_controls(r.ctl.clone()));
    ptt(&sink);
    wait_line(&raw, "Playing Halo");
    settle();
    assert!(!r.last_is_review(), "the result stays on screen for its hold; the older review must not cover it: {:?}", raw.inner.ops());
    let result_at = raw.inner.ops().iter().rposition(|o| matches!(o, Op::Show(p) if p.lines.iter().any(|l| l.text == "Playing Halo"))).unwrap();
    // then the result's hide applies and the older review comes back
    wait("the older review is back after the hide", || r.last_is_review());
    let ops = raw.inner.ops();
    let back_at = ops.iter().rposition(|o| matches!(o, Op::Show(p) if p.review.is_some())).unwrap();
    assert!(back_at > result_at, "the review came after the result: {ops:?}");
    assert!(ops[result_at..back_at].contains(&Op::Hide), "by way of the hide, not on top of the result: {ops:?}");
    assert_eq!(r.desk.parked().map(|p| p.0), Some(first), "the same approval");
    assert!(r.desk.review_up());
}

#[test]
fn s2_a_task_that_parks_its_own_approval_shows_that_review_at_once() {
    let raw = StickyPanel::new();
    let brain = PlanBrain::new(reply(vec![Line::new("Plan", Kind::Info)], 3), vec![docs("WWII")]);
    let pr = Arc::new(ParkingRunner { desk: Mutex::new(None), hold: 30 });
    let sink = sink_runner(raw.clone(), brain, pr.clone(), "write an essay about the war");
    let r = R::on(raw.clone(), sink.tagged_panel());
    *pr.desk.lock().unwrap() = Some(r.desk.clone());
    let older = r.desk.park(parked()); // an older approval is pending; the task replaces it
    let sink = Arc::new(sink.with_controls(r.ctl.clone()));
    ptt(&sink);
    wait("the task's own review is on screen at once (its hold is 30 s, no hide yet)", || r.last_is_review());
    let (now, _) = r.desk.parked().expect("pending");
    assert_ne!(now, older, "the review is the new task's approval");
    wait("the desk knows it is up", || r.desk.review_up());
    assert!(!raw.inner.ops().contains(&Op::Hide), "no hide was needed: {:?}", raw.inner.ops());
}

// =============================== seams the builder has not added yet ===============================
mod seam {
    use super::*;
    use crate::so::safety::activity::{on_menu_with, say_via, CLEAR_MENU_ID};

    /// The real tray path: `on_menu_with` + `say_via(ui)` (the handler's `say`), over the same tagged panel.
    #[test]
    fn tray_the_real_say_goes_through_the_tagged_panel_with_a_fresh_owner() {
        let r = R::new();
        r.review_up();
        let say = say_via(r.ui.clone());
        assert!(on_menu_with(CLEAR_MENU_ID, &|| true, &*say));
        assert!(r.fake.all_line_texts().iter().any(|t| t == "Activity log cleared"));
        let d = r.desk.chord(ChordKey::Enter, r.press_at());
        assert!(matches!(d, Decision::Ignored(Why::NotVisible)), "{}", label(&d));
        assert_eq!(r.timers.lock().unwrap()[0].0, Duration::from_secs(3), "hidden after 3 s through the controls' timer");
        r.run_timer();
        assert!(r.last_is_review(), "the review is back after the text hides");
    }

    /// `Controls::task_started` (default no-op) records the pending approval's id; `task_ended` shows a review
    /// only when the pending id differs from it (a task that never called `task_started` records None).
    #[test]
    fn a1_a_review_parked_by_this_task_is_shown_at_task_ended_without_a_hide() {
        let r = R::new();
        r.ctl.task_started();
        r.desk.park(parked());
        r.ctl.task_ended();
        assert!(r.last_is_review());
        assert!(r.desk.review_up());
    }
    #[test]
    fn a1_an_older_pending_review_is_not_shown_at_task_ended() {
        let r = R::new();
        r.desk.park(parked());
        r.ctl.task_started();
        r.ctl.task_ended();
        assert_eq!(r.review_shows(), 0, "{:?}", r.fake.ops());
        assert!(!r.desk.review_up());
    }
}
