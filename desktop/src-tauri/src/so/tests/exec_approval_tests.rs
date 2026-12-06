// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 7a Q1-Q9 (park / resume / queue) and S1-S10 (stop) through the executor and the desk with fakes: a scripted
//! link, a fake writer, a fake paster that follows the plan's paste contract, a fake front-app check, an injected
//! clock. Plan: draft/step-7a-plan.md (c), (d), (e), (h), (i), (j), FQ16.
//!
//! Not testable through the 7a stubs (reported): Q7's panel half (owner ids in `TaggedPanel`: `next_owner` is
//! checked, the "hide with pending re-shows the review" half needs the real `Controls`), Q9, and the real-paster
//! rows P1-P7 (increment 4).
use super::exec_support::*;
use super::rules_support::{captured, in_child, info, install_capture, run_isolated, settle, wait, FakeCatalog, FakeClock as SinkClock, FakeLauncher, FakeMedia, FakePanel, FakeRec, FakeStopper, FakeTap, FakeTr, Log, SAMPLES};
use crate::so::brain::draft::DraftError;
use crate::so::brain::plan::MediaArg;
use crate::so::exec::paste::PasteError;
use crate::so::exec::Res;
use crate::so::link::protocol::{Command, ResultCode};
use crate::so::link::server::LinkError;
use crate::so::panel::next_owner;
use crate::so::rules::phrase::{match_command, FastCommand};
use crate::so::rules::router::FastRouter;
use crate::so::safety::activity::Ev;
use crate::so::safety::approval::{ChordKey, Decision, Why};
use crate::so::safety::Controls;
use crate::so::stt::sink::SpeechSink;
use crate::so::settings::HotkeyChoice;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use ResultCode::*;

fn count_cmd(r: &Rig, c: &Command) -> usize {
    r.browser.cmds().iter().filter(|x| *x == c).count()
}
fn has_line(shown: &[Shown], needle: &str) -> bool {
    all_lines(shown).iter().any(|l| l.contains(needle))
}
fn stop_from(r: &Rig) -> impl Fn() + Send + Sync + 'static {
    let e = r.exec.clone();
    move || {
        e.stop();
    }
}
/// The three-step chain of Q1: YouTube, a Docs essay, a calendar event (no guests).
fn chain() -> [crate::so::brain::plan::Step; 3] {
    [yt("Blinding Lights"), docs("WWII"), cal("Review", &[])]
}

// ---------- Q1 ----------
#[test]
fn q1_youtube_runs_then_docs_drafts_and_parks_calendar_is_not_requested_and_the_executor_is_free() {
    let r = Rig::new();
    r.browser.script(vec![ok(Playing)]);
    let rep = r.run(&chain());
    assert_eq!(r.browser.cmds().len(), 1, "only YouTube: {:?}", r.browser.cmds());
    assert!(matches!(r.browser.cmds()[0], Command::YtPlay { .. }));
    assert_eq!(r.writer.calls(), vec![("WWII".to_string(), 300)]);
    let (id, parked) = r.desk.parked().expect("parked");
    assert_eq!(rep.awaiting, Some(id));
    assert_eq!(parked.draft.as_deref(), Some(DRAFT));
    assert_eq!(rep.steps.first().map(|s| s.res), Some(Res::Ext(Playing)));
    assert_eq!(rep.steps.last().map(|s| s.res), Some(Res::Awaiting), "the parked step reports Awaiting");
    assert!(!r.exec.busy(), "the executor is free while the approval waits");
    assert!(r.swallow.is_filled(), "hotkey+Enter/Esc are swallowed from park on");
    assert!(r.act.evs().contains(&Ev::Parked));
    assert!(r.paster.pasted().is_empty());
}

#[test]
fn q1_a_failed_draft_does_not_park_and_ends_the_chain() {
    for e in [DraftError::NoKey, DraftError::Offline, DraftError::Timeout, DraftError::BadReply, DraftError::Failed] {
        let r = Rig::new();
        r.writer.script(vec![Err(e)]);
        let rep = r.run(&[docs("WWII"), media(MediaArg::Next)]);
        assert!(rep.awaiting.is_none() && r.desk.parked().is_none(), "{e:?}");
        assert_eq!(rep.steps.last().map(|s| s.res), Some(Res::Draft(e)));
        assert!(r.media.presses().is_empty(), "the chain stops at the failed draft");
        assert!(r.browser.reqs().is_empty());
    }
}

// ---------- Q2 ----------
#[test]
fn q2_a_task_that_runs_while_the_review_is_hidden_swallows_the_press_and_the_review_comes_back() {
    let r = Rig::new();
    r.run(&[docs("t")]);
    let (id, _) = r.desk.parked().unwrap();
    r.desk.shown(id);
    r.desk.hidden(); // task B's text covers the review
    r.browser.hold();
    r.browser.script(vec![ok(Playing)]);
    let e = r.exec.clone();
    let b = std::thread::spawn(move || e.run(&[yt("Halo")]));
    wait("task B is running", || r.browser.reqs().len() == 1);
    assert!(r.exec.busy());
    r.clock.set(elapsed_ms(&r.clock) + 5000);
    let dec = r.desk.chord(ChordKey::Enter, r.clock.at(elapsed_ms(&r.clock) - 100));
    assert!(matches!(dec, Decision::Ignored(Why::NotVisible)), "swallowed, not approved");
    assert!(r.desk.parked().is_some() && r.swallow.is_filled());
    r.browser.release();
    b.join().expect("task B finishes");
    assert!(!r.exec.busy());
    // the review returns, and a NEW press approves
    r.browser.script(vec![ok(EditorOpen), ok(EditorOpen)]);
    r.approve_and_resume();
    assert_eq!(r.paster.pasted(), vec![DRAFT.to_string()]);
}

// ---------- Q3 ----------
#[test]
fn q3_approve_opens_the_doc_checks_it_pastes_the_exact_draft_then_the_calendar_runs() {
    let r = Rig::new();
    r.browser.script(vec![ok(Playing)]);
    r.run(&chain());
    r.browser.script(vec![ok(EditorOpen), ok(EditorOpen), ok(Saved)]);
    let rep = r.approve_and_resume();
    let cmds = r.browser.cmds();
    assert_eq!(cmds.len(), 4, "{cmds:?}");
    assert!(matches!(cmds[0], Command::YtPlay { .. }));
    assert_eq!(cmds[1], Command::DocsOpen);
    assert_eq!(cmds[2], Command::DocsCheck, "docs_check runs inside ready(), before Cmd+V");
    assert!(matches!(cmds[3], Command::CalSave { .. }), "then the calendar: {:?}", cmds[3]);
    let reqs = r.browser.reqs();
    assert_eq!((reqs[1].1, reqs[2].1), (PAGE_WAIT, DOCS_CHECK_WAIT));
    assert_eq!(reqs[3].1, CAL_WAIT);
    assert_eq!(r.paster.pasted(), vec![DRAFT.to_string()], "exactly the reviewed draft, byte for byte");
    assert_eq!(r.paster.events(), vec!["snapshot", "write", "cmd_v", "restore"]);
    assert!(rep.awaiting.is_none());
    assert_eq!(rep.steps.last().map(|s| s.res), Some(Res::Ext(Saved)));
    assert!(r.act.evs().contains(&Ev::Approved));
}

#[test]
fn q3_the_docs_check_that_is_not_the_front_tab_means_no_paste_and_a_restored_clipboard() {
    let r = Rig::new();
    r.run(&[docs("t")]);
    r.browser.script(vec![ok(EditorOpen), ok(NotFront)]);
    let shown = r.approve_and_resume_shown();
    assert!(r.paster.pasted().is_empty());
    assert_eq!(r.paster.count("cmd_v"), 0);
    assert_eq!(r.paster.count("restore"), 1, "the clipboard is given back at once");
    assert!(has_line(&shown, "The new Doc wasn't in front: nothing pasted"), "{:?}", all_lines(&shown));
    assert_eq!(count_cmd(&r, &Command::DocsCheck), 1, "docs_check is never retried");
}

#[test]
fn q3_chrome_not_in_front_means_no_paste() {
    let r = Rig::new();
    r.run(&[docs("t")]);
    r.front.set_chrome(false);
    r.browser.script(vec![ok(EditorOpen), ok(EditorOpen)]);
    let rep = r.approve_and_resume();
    assert!(r.paster.pasted().is_empty(), "NotChrome: nothing pasted");
    assert_eq!(r.paster.count("cmd_v"), 0);
    assert_eq!(r.paster.count("restore"), 1);
    assert!(!rep.steps.last().is_some_and(|s| s.res.ok()));
}

// ---------- Q4 ----------
#[test]
fn q4_skip_runs_nothing_more_and_the_next_task_is_unaffected() {
    let r = Rig::new();
    r.browser.script(vec![ok(Playing)]);
    r.run(&chain());
    match r.press(ChordKey::Esc, 700) {
        Decision::Skipped { not_run, line } => {
            assert_eq!(not_run, 1, "the calendar step after the skipped Doc");
            assert!(line.starts_with("Skipped"), "{line}");
        }
        Decision::Granted(_) => panic!("Granted"),
        Decision::Ignored(w) => panic!("Ignored({w:?})"),
    }
    assert_eq!(r.browser.cmds().len(), 1, "no docs_open, no cal_save");
    assert!(r.paster.pasted().is_empty());
    assert!(r.desk.parked().is_none() && !r.swallow.is_filled());
    r.browser.script(vec![ok(Playing)]);
    assert_eq!(r.run(&[yt("Halo")]).steps[0].res, Res::Ext(Playing), "the executor is free");
}

// ---------- Q5 ----------
#[test]
fn q5_the_retry_budget_of_3_counts_over_the_whole_chain_before_and_after_the_park() {
    let r = Rig::new();
    r.browser.script(vec![ok(Busy), ok(Busy), ok(Playing)]);
    let rep = r.run(&[yt("a b"), docs("t")]);
    assert_eq!(rep.retries, 2);
    assert_eq!(r.desk.parked().unwrap().1.retries, 2, "the used retries travel with the parked task");
    r.browser.script(vec![ok(Busy), ok(Busy), ok(EditorOpen), ok(EditorOpen)]);
    let rep = r.approve_and_resume();
    assert_eq!(count_cmd(&r, &Command::DocsOpen), 2, "1 retry left: the 4th retry of the chain does not happen");
    assert_eq!(rep.steps.last().map(|s| s.res), Some(Res::Ext(Busy)));
    assert_eq!(rep.retries, 3);
    assert!(r.paster.pasted().is_empty());
}

// ---------- Q6 ----------
#[test]
fn q6_the_task_deadline_restarts_at_the_resume() {
    let r = Rig::new();
    let c = r.clock.clone();
    r.browser.set_hook(move |i, _| {
        if i == 0 {
            c.set(80_000);
        }
    });
    r.browser.script(vec![ok(Playing)]);
    r.run(&[yt("a b"), docs("t")]);
    assert!(r.desk.parked().is_some(), "80 s into the 90 s deadline the draft still ran and parked");
    r.browser.script(vec![ok(EditorOpen), ok(EditorOpen)]);
    let rep = r.approve_and_resume();
    let reqs = r.browser.reqs();
    assert_eq!(reqs[1], (Command::DocsOpen, PAGE_WAIT), "a fresh 90 s: the wait is not capped to the ~10 s left of the old deadline");
    assert!(rep.steps.iter().all(|s| s.res != Res::Deadline));
    assert_eq!(r.paster.pasted().len(), 1);
}

// ---------- Q7 (the part the stubs allow) ----------
#[test]
fn q7_every_owner_id_is_new_and_increasing_also_across_threads() {
    let a = next_owner();
    let b = next_owner();
    assert!(b > a, "{a} {b}");
    let hs: Vec<_> = (0..8).map(|_| std::thread::spawn(|| (0..25).map(|_| next_owner()).collect::<Vec<u64>>())).collect();
    let mut all: Vec<u64> = hs.into_iter().flat_map(|h| h.join().unwrap()).collect();
    let n = all.len();
    all.sort_unstable();
    all.dedup();
    assert_eq!(all.len(), n, "no id is handed out twice");
    assert!(all.iter().all(|x| *x > b));
}

// ---------- Q8 ----------
#[test]
fn q8_try_resume_that_loses_a_race_gives_the_grant_back_and_restore_puts_it_back() {
    let r = Rig::new();
    r.run(&[docs("t")]);
    let id = r.desk.parked().unwrap().0;
    let g = r.approve();
    r.browser.hold();
    r.browser.script(vec![ok(Playing)]);
    let e = r.exec.clone();
    let b = std::thread::spawn(move || e.run(&[yt("Halo")]));
    wait("task B is running", || r.exec.busy() && r.browser.reqs().len() == 1);
    let g = match r.exec.try_resume(g) {
        Err(g) => g,
        Ok(_) => panic!("a second task must not start while one runs"),
    };
    assert_eq!(g.id(), id);
    assert!(r.desk.restore(g), "same epoch: the approval is back");
    let (rid, p) = r.desk.parked().expect("pending again");
    assert_eq!((rid, p.draft.as_deref()), (id, Some(DRAFT)));
    assert!(r.swallow.is_filled());
    r.browser.release();
    b.join().unwrap();
    assert!(r.paster.pasted().is_empty() && count_cmd(&r, &Command::DocsOpen) == 0, "nothing of the Doc ran");
}

// ---------- S1 ----------
#[test]
fn s1_stop_during_a_request_is_stopped_the_link_command_is_cancelled_and_nothing_new_starts() {
    let r = Rig::new();
    let seen = Arc::new(AtomicBool::new(false));
    let (e, s2) = (r.exec.clone(), seen.clone());
    r.browser.set_hook(move |_, flag| {
        assert!(e.stop(), "a task is running");
        s2.store(flag.load(Ordering::SeqCst), Ordering::SeqCst);
    });
    let rep = r.run(&[yt("a b"), docs("t"), media(MediaArg::Next)]);
    assert!(seen.load(Ordering::SeqCst), "the flag the link command waits on is set: the command is cancelled");
    assert_eq!(rep.steps.last().map(|s| s.res), Some(Res::Stopped));
    assert_eq!(r.browser.reqs().len(), 1);
    assert!(r.writer.calls().is_empty(), "no draft after a stop");
    assert!(r.desk.parked().is_none() && rep.awaiting.is_none());
    assert!(r.media.presses().is_empty());
    assert!(elapsed_ms(&r.clock) < 1000, "no op starts later than 1 s after the request");
}

// ---------- S2 ----------
#[test]
fn s2_stop_during_the_draft_means_no_park_and_the_late_draft_is_dropped() {
    let r = Rig::new();
    r.writer.set_hook(stop_from(&r));
    let rep = r.run(&[docs("t"), media(MediaArg::Next)]);
    assert!(rep.awaiting.is_none(), "no park");
    assert!(r.desk.parked().is_none() && !r.swallow.is_filled());
    assert_eq!(rep.steps.last().map(|s| s.res), Some(Res::Stopped));
    assert!(r.browser.reqs().is_empty() && r.media.presses().is_empty());
    assert!(!r.act.evs().contains(&Ev::Parked));
    assert!(r.paster.pasted().is_empty());
}

// ---------- S3 ----------
#[test]
fn s3_stop_while_parked_drops_the_approval_and_nothing_runs() {
    let r = Rig::new();
    let (controls, ui) = controls_on(&r);
    r.run(&[docs("t"), media(MediaArg::Next)]);
    assert!(r.desk.parked().is_some());
    controls.show_pending(); // the review is on screen
    assert!(!ui.has("Stopped"), "nothing said yet");
    assert!(controls.stop(), "stopping an approval counts as something stopped");
    assert!(r.desk.parked().is_none());
    assert!(!r.swallow.is_filled(), "the keys are released");
    assert!(ui.has("Stopped"), "\"Stopped\" is shown: {:?}", ui.texts());
    // a chord after the stop decides nothing (the desk is used directly: there is no approval to `press`)
    let began = r.clock.at(elapsed_ms(&r.clock) + 700);
    r.clock.set(elapsed_ms(&r.clock) + 800);
    assert!(matches!(r.desk.chord(ChordKey::Enter, began), Decision::Ignored(Why::NonePending)));
    assert!(matches!(r.desk.chord(ChordKey::Esc, began), Decision::Ignored(Why::NonePending)));
    assert!(r.browser.reqs().is_empty() && r.paster.pasted().is_empty() && r.media.presses().is_empty());
    assert!(r.act.evs().contains(&Ev::Stopped), "{:?}", r.act.evs());
    assert!(!r.exec.stop(), "nothing left to stop");
}

// ---------- S4 ----------
#[test]
fn s4_the_five_stop_phrases_are_the_stop_fast_command_and_other_phrases_are_not() {
    for p in ["stop", "stop it", "stop that", "cancel", "cancel that", "Stop.", "STOP IT!", "please stop", "cancel that, please"] {
        assert_eq!(match_command(p), Some(FastCommand::Stop), "{p:?}");
    }
    for p in ["stop the music please now", "stopwatch", "don't stop", "pause", "open stop"] {
        assert_ne!(match_command(p), Some(FastCommand::Stop), "{p:?}");
    }
}

#[test]
fn s4_a_spoken_stop_reaches_controls_not_the_brain_and_nothing_running_says_so() {
    run_isolated(module_path!(), "s4_inner");
}
#[test]
#[ignore]
fn s4_inner() {
    if !in_child() {
        return;
    }
    install_capture();
    let clock = SinkClock::new();
    let router = Arc::new(FastRouter::new(Arc::new(FakeMedia::default()), FakeCatalog::new(vec![]), Arc::new(FakeLauncher::default()), clock.clone()));
    let brain = PlanBrain::new(super::brain_support::reply(vec![info("Plan"), info("x")], 5), vec![yt("a b")]);
    let controls = FakeControls::new();
    controls.stop_result.store(false, Ordering::SeqCst);
    let rec = Arc::new(FakeRec { samples: Mutex::new(Some(vec![0.1; SAMPLES])) });
    let tr = Arc::new(FakeTr { log: Arc::new(Log::default()), result: Mutex::new(Ok("stop".into())), delay: Mutex::new(Duration::ZERO) });
    let panel = Arc::new(FakePanel::default());
    let sink = SpeechSink::with_brain(rec.clone(), tr.clone(), panel.clone(), clock.clone(), Arc::new(FakeTap), Arc::new(FakeStopper), Box::new(|| HotkeyChoice::Fn), router, brain.clone())
        .with_controls(controls.clone());
    let rig = super::rules_support::Rig { log: Arc::new(Log::default()), rec, tr, panel, clock, sink: Arc::new(sink) };
    rig.ptt();
    rig.wait_line("Nothing to stop");
    settle();
    assert_eq!(controls.stops.load(Ordering::SeqCst), 1, "Controls::stop was asked once");
    assert_eq!(brain.plan_calls.load(Ordering::SeqCst) + brain.think_calls.load(Ordering::SeqCst), 0, "no brain call");
    assert!(captured().iter().any(|l| l.contains("fast_rule outcome=8 ")), "fast-rule outcome 8: {:?}", captured());
}

// Review S3: a spoken stop is logged once, by the executor/desk (increment 3), never by the sink; the sink keeps only
// its fast-rule metric and Ev::Blocked.
fn sink_with_activity(text: &str, stop_result: bool) -> (super::rules_support::Rig, Arc<FakeActivity>, Arc<FakeControls>) {
    let clock = SinkClock::new();
    let router = Arc::new(FastRouter::new(Arc::new(FakeMedia::default()), FakeCatalog::new(vec![]), Arc::new(FakeLauncher::default()), clock.clone()));
    let brain = PlanBrain::new(super::brain_support::reply(vec![info("Plan"), info("x")], 5), vec![yt("a b")]);
    let controls = FakeControls::new();
    controls.stop_result.store(stop_result, Ordering::SeqCst);
    let act = FakeActivity::new();
    let rec = Arc::new(FakeRec { samples: Mutex::new(Some(vec![0.1; SAMPLES])) });
    let tr = Arc::new(FakeTr { log: Arc::new(Log::default()), result: Mutex::new(Ok(text.into())), delay: Mutex::new(Duration::ZERO) });
    let panel = Arc::new(FakePanel::default());
    let sink = SpeechSink::with_brain(rec.clone(), tr.clone(), panel.clone(), clock.clone(), Arc::new(FakeTap), Arc::new(FakeStopper), Box::new(|| HotkeyChoice::Fn), router, brain)
        .with_controls(controls.clone())
        .with_activity(act.clone());
    (super::rules_support::Rig { log: Arc::new(Log::default()), rec, tr, panel, clock, sink: Arc::new(sink) }, act, controls)
}

#[test]
fn s3_a_spoken_stop_makes_no_sink_activity_row_whether_or_not_something_stopped() {
    for (said, stopped, line) in [("stop", true, "Stopped"), ("cancel that", false, "Nothing to stop")] {
        let (rig, act, controls) = sink_with_activity(said, stopped);
        rig.ptt();
        rig.wait_line(line);
        settle();
        assert_eq!(controls.stops.load(Ordering::SeqCst), 1, "{said:?}: Controls::stop asked once");
        assert!(!act.evs().iter().any(|e| matches!(e, Ev::Stopped)), "{said:?}: the sink must not record Ev::Stopped: {:?}", act.rows());
        assert!(act.rows().is_empty(), "{said:?}: the sink records nothing for a spoken stop: {:?}", act.rows());
    }
}

#[test]
fn s3_a_blocked_request_still_records_the_blocked_row_through_the_sink() {
    let (rig, act, _c) = sink_with_activity("buy airpods now", true);
    rig.ptt();
    rig.wait_line("I can't pay, buy, transfer money or log in: please do that yourself");
    settle();
    let evs = act.evs();
    assert_eq!(evs.iter().filter(|e| matches!(e, Ev::Blocked)).count(), 1, "{:?}", act.rows());
    assert!(!evs.iter().any(|e| matches!(e, Ev::Stopped)));
}

// ---------- S5 / S5b / S6 ----------
#[test]
fn s5_stop_during_the_settle_after_cmd_v_still_restores_the_clipboard_and_says_stopped() {
    let r = Rig::new();
    r.run(&[docs("t")]);
    r.paster.set_settle_hook(stop_from(&r));
    r.browser.script(vec![ok(EditorOpen), ok(EditorOpen)]);
    let shown = r.approve_and_resume_shown();
    assert_eq!(r.paster.events(), vec!["snapshot", "write", "cmd_v", "restore"], "Cmd+V happened, the restore ran");
    assert!(has_line(&shown, "Stopped"), "{:?}", all_lines(&shown));
}

#[test]
fn s5b_stop_during_ready_means_no_cmd_v_a_restored_clipboard_and_stopped() {
    let r = Rig::new();
    r.run(&[docs("t")]);
    let e = r.exec.clone();
    r.browser.set_hook(move |i, _| {
        if i == 1 {
            e.stop(); // inside docs_check
        }
    });
    r.browser.script(vec![ok(EditorOpen), ok(EditorOpen)]);
    let shown = r.approve_and_resume_shown();
    assert_eq!(r.paster.count("cmd_v"), 0);
    assert_eq!(r.paster.count("restore"), 1);
    assert!(r.paster.pasted().is_empty());
    assert!(has_line(&shown, "Stopped"), "{:?}", all_lines(&shown));
}

#[test]
fn s6_stop_after_docs_open_before_the_paste_says_a_blank_doc_was_left_open() {
    let r = Rig::new();
    r.run(&[docs("t")]);
    r.browser.ignore_stop.store(true, Ordering::SeqCst);
    let e = r.exec.clone();
    r.browser.set_hook(move |i, _| {
        if i == 0 {
            e.stop(); // docs_open is answered, the stop came before the paste
        }
    });
    r.browser.script(vec![ok(EditorOpen), ok(EditorOpen)]);
    let shown = r.approve_and_resume_shown();
    assert_eq!(r.paster.count("cmd_v"), 0, "nothing is pasted");
    assert!(r.paster.pasted().is_empty());
    assert!(has_line(&shown, "Stopped: a blank Google Doc was left open"), "{:?}", all_lines(&shown));
}

// ---------- S7 / S8 ----------
#[test]
fn s7_a_stop_with_nothing_running_or_pending_changes_nothing() {
    let r = Rig::new();
    assert!(!r.exec.stop());
    assert!(r.desk.parked().is_none());
    assert!(r.browser.reqs().is_empty() && r.media.presses().is_empty());
}

#[test]
fn s8_a_stop_before_the_task_registers_does_not_poison_the_next_task() {
    let r = Rig::new();
    r.exec.stop();
    r.exec.stop();
    r.browser.script(vec![ok(Playing)]);
    assert_eq!(r.run(&[yt("a b")]).steps[0].res, Res::Ext(Playing));
    // also for a task that parks and resumes
    r.exec.stop();
    r.run(&[docs("t")]);
    assert!(r.desk.parked().is_some(), "a stop with nothing pending did not touch the new approval");
}

// ---------- S10 ----------
#[test]
fn s10_calendar_saved_texts_without_and_with_guests() {
    let r = Rig::new();
    r.browser.script(vec![ok(Saved)]);
    let (_, shown) = r.plan(&[cal("Review", &[])]);
    assert!(has_line(&shown, CAL_SAVED_TEXT), "{:?}", all_lines(&shown));
    let r = Rig::new();
    r.run(&[cal("Sync", &["a@b.co"])]);
    r.browser.script(vec![ok(Saved)]);
    let shown = r.approve_and_resume_shown();
    assert!(has_line(&shown, CAL_INVITED_TEXT), "{:?}", all_lines(&shown));
}

#[test]
fn s10_stop_after_the_save_click_says_the_event_may_have_been_saved() {
    let r = Rig::new();
    r.browser.set_hook(move |_, _| {});
    let e = r.exec.clone();
    r.browser.set_hook(move |_, _| {
        e.stop();
    });
    let (_, shown) = r.plan(&[cal("Review", &[])]);
    let lines = all_lines(&shown);
    assert!(lines.iter().any(|l| l.contains("Stopped: the event may have been saved") && !l.contains("invitations")), "{lines:?}");
}

#[test]
fn s10_stop_with_guests_says_the_event_may_have_been_saved_and_invitations_sent() {
    let r = Rig::new();
    r.run(&[cal("Sync", &["a@b.co"])]);
    stop_in_request(&r);
    let shown = r.approve_and_resume_shown();
    assert!(has_line(&shown, "Stopped: the event may have been saved and invitations sent"), "{:?}", all_lines(&shown));
}
fn stop_in_request(r: &Rig) {
    let e = r.exec.clone();
    r.browser.set_hook(move |_, _| {
        e.stop();
    });
}

#[test]
fn s10_a_deadline_a_link_timeout_or_a_lost_link_during_cal_save_say_it_may_have_been_saved_and_never_resend() {
    for first in [err(LinkError::Timeout), err(LinkError::Lost)] {
        let r = Rig::new();
        r.browser.script(vec![first, ok(Saved)]);
        let (_, shown) = r.plan(&[cal("Review", &[])]);
        assert!(has_line(&shown, "Took too long: the event may have been saved"), "{first:?}: {:?}", all_lines(&shown));
        assert_eq!(r.browser.reqs().len(), 1, "never re-sent after it was sent");
    }
    // the deadline passing during the request
    let r = Rig::new();
    let c = r.clock.clone();
    r.browser.set_hook(move |_, _| c.set(95_000));
    r.browser.script(vec![err(LinkError::Timeout), ok(Saved)]);
    let (_, shown) = r.plan(&[cal("Review", &[])]);
    assert!(has_line(&shown, "Took too long: the event may have been saved"), "{:?}", all_lines(&shown));
    assert_eq!(r.browser.reqs().len(), 1);
    // with guests the text is the same (the plan has one "Took too long" text)
    let r = Rig::new();
    r.run(&[cal("Sync", &["a@b.co"])]);
    r.browser.script(vec![err(LinkError::Lost), ok(Saved)]);
    let shown = r.approve_and_resume_shown();
    assert!(has_line(&shown, "Took too long: the event may have been saved"), "{:?}", all_lines(&shown));
}

#[test]
fn s10_the_cal_save_wait_is_cal_wait_capped_by_the_time_left() {
    let r = Rig::new();
    r.browser.script(vec![ok(Saved)]);
    r.run(&[cal("Review", &[])]);
    assert_eq!(r.browser.reqs()[0].1, CAL_WAIT);
    let r = Rig::new();
    let c = r.clock.clone();
    r.browser.set_hook(move |i, _| {
        if i == 0 {
            c.set(70_000);
        }
    });
    r.browser.script(vec![ok(Playing), ok(Saved)]);
    r.run(&[yt("a b"), cal("Review", &[])]);
    let w = r.browser.reqs()[1].1;
    assert!(w <= Duration::from_secs(20) && w >= Duration::from_secs(15), "{w:?}: capped to the ~20 s left of the 90 s deadline");
}

#[test]
fn s10_cal_save_retries_only_for_busy_or_not_sent_after_a_resume_too() {
    let r = Rig::new();
    r.run(&[cal("Sync", &["a@b.co"])]);
    r.browser.script(vec![ok(Busy), ok(Saved)]);
    r.approve_and_resume();
    assert_eq!(r.browser.reqs().len(), 2);
    let r = Rig::new();
    r.run(&[cal("Sync", &["a@b.co"])]);
    r.browser.script(vec![ok(Timeout), ok(Saved)]);
    r.approve_and_resume();
    assert_eq!(r.browser.reqs().len(), 1, "an ext timeout may mean it saved");
}

// ---------- the 7a result codes (plan (m)) ----------
#[test]
fn m_the_7a_res_codes_are_the_plan_integers() {
    assert_eq!(Res::Ext(Saved).code(), 24);
    assert_eq!(Res::Ext(NotFront).code(), 25);
    assert_eq!(Res::Skipped.code(), 70);
    assert_eq!(Res::Awaiting.code(), 71);
    let draft = [DraftError::NoKey, DraftError::Keychain, DraftError::Offline, DraftError::Timeout, DraftError::KeyInvalid, DraftError::Busy, DraftError::Limit, DraftError::BadReply, DraftError::Failed];
    for (i, e) in draft.into_iter().enumerate() {
        assert_eq!(Res::Draft(e).code(), 50 + i as u8, "{e:?}");
    }
    let paste = [PasteError::NotChrome, PasteError::NotFront, PasteError::ClipboardTooBig, PasteError::Clipboard, PasteError::Keys, PasteError::Stopped];
    for (i, e) in paste.into_iter().enumerate() {
        assert_eq!(Res::Paste(e).code(), 60 + i as u8, "{e:?}");
    }
}

// ---------- the executor's activity rows ----------
#[test]
fn the_executor_records_task_start_steps_and_the_park_as_integers() {
    let r = Rig::new();
    r.browser.script(vec![ok(Playing)]);
    r.run(&[yt("a b"), docs("t")]);
    let evs = r.act.evs();
    assert_eq!(evs.first(), Some(&Ev::TaskStart), "{evs:?}");
    assert!(evs.contains(&Ev::Step) && evs.contains(&Ev::Parked), "{evs:?}");
}
