// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 7a increment 3 seams through the executor and desk with fakes: a stale grant, the special panel texts
//! (S6, S10, FQ16), the draft wait and its limits (S2, O1, O7), and Calendar values frozen at park (C1, C6).
//! Plan: draft/step-7a-plan.md (c), (e), (h), (j), FQ16. Injected clock; real waits are at most a few tens of ms.
use super::exec_support::*;
use super::rules_support::wait;
use crate::so::brain::draft::DraftError;
use crate::so::brain::plan::{Action, MediaArg, Risk, Step};
use crate::so::exec::executor::TaskReport;
use crate::so::exec::{ExecConfig, Res};
use crate::so::link::commands::LinkState;
use crate::so::link::protocol::{Command, ResultCode};
use crate::so::safety::activity::Ev;
use crate::so::safety::approval::review_view;
use crate::so::settings::HotkeyChoice;
use chrono::TimeZone;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use ResultCode::*;

fn has_line(shown: &[Shown], needle: &str) -> bool {
    all_lines(shown).iter().any(|l| l.contains(needle))
}
/// A line whose whole text (after the "N. " step number) is `text`.
fn has_exact(shown: &[Shown], text: &str) -> bool {
    all_lines(shown).iter().any(|l| l.split_once(". ").map_or(l.as_str(), |x| x.1) == text)
}
fn quick() -> ExecConfig {
    ExecConfig { poll: Duration::from_millis(5), ..cfg() }
}

// ---------- Desk::current and a stale grant ----------
#[test]
fn a_stop_between_granted_and_try_resume_gives_the_grant_back_stale_and_runs_nothing() {
    let r = Rig::new();
    r.run(&[docs("t"), media(MediaArg::Next)]);
    let g = r.approve();
    assert!(r.desk.current(&g), "fresh from the desk");
    r.exec.stop(); // the user pressed Esc twice in that gap: epoch + 1
    assert!(!r.desk.current(&g), "stale");
    let g = match r.exec.try_resume(g) {
        Err(g) => g,
        Ok(_) => panic!("a stale grant must not run"),
    };
    assert!(!r.exec.busy(), "the running slot taken for the attempt is free again");
    assert!(!r.desk.restore(g), "a stale grant is not restored");
    assert!(r.desk.parked().is_none() && !r.swallow.is_filled());
    assert!(r.act.evs().contains(&Ev::Stopped), "{:?}", r.act.evs());
    assert!(r.browser.reqs().is_empty() && r.paster.pasted().is_empty() && r.media.presses().is_empty(), "nothing ran");
    // the executor is fine afterwards
    r.browser.script(vec![ok(Playing)]);
    assert_eq!(r.run(&[yt("a b")]).steps[0].res, Res::Ext(Playing));
}

#[test]
fn current_is_true_across_a_restore_and_false_after_a_newer_park() {
    let r = Rig::new();
    r.run(&[docs("t")]);
    let g = r.approve();
    let id = g.id();
    assert!(r.desk.restore(g));
    let g = r.approve(); // the restored approval can be approved again
    assert_eq!(g.id(), id);
    assert!(r.desk.current(&g));
    r.run(&[docs("newer")]);
    assert!(!r.desk.current(&g), "a newer park moves the epoch");
}

// ---------- special texts (S6, S10, FQ16) ----------
// Inc 5 review S2: after the Save was sent, ANY non-clean answer may hide a saved event: one text, never a retry.
#[test]
fn s10_fix_s2_an_error_cancelled_or_bad_result_after_the_save_was_sent_says_the_event_may_have_been_saved() {
    for first in [ok(Error), ok(Cancelled), ok(Playing), ok(EditorOpen), ok(NotFront), ok(Ad)] {
        let r = Rig::new();
        r.browser.script(vec![first, ok(Saved)]);
        let (_, shown) = r.plan(&[cal("Review", &[])]);
        assert!(has_line(&shown, "Took too long: the event may have been saved"), "{first:?}: {:?}", all_lines(&shown));
        assert!(!has_line(&shown, "Something went wrong"), "{first:?}: {:?}", all_lines(&shown));
        assert_eq!(r.browser.reqs().len(), 1, "never re-sent after it was sent: {first:?}");
    }
    // with guests (the approval path) the text is the same
    for first in [ok(Error), ok(Cancelled), ok(Playing)] {
        let r = Rig::new();
        r.run(&[cal("Sync", &["a@b.co"])]);
        r.browser.script(vec![first, ok(Saved)]);
        let shown = r.approve_and_resume_shown();
        assert!(has_line(&shown, "Took too long: the event may have been saved"), "{first:?}: {:?}", all_lines(&shown));
        assert_eq!(r.browser.reqs().len(), 1, "{first:?}");
    }
}

#[test]
fn s10_an_extension_timeout_during_cal_save_says_the_event_may_have_been_saved() {
    let r = Rig::new();
    r.browser.script(vec![ok(Timeout), ok(Saved)]);
    let (_, shown) = r.plan(&[cal("Review", &[])]);
    assert!(has_line(&shown, "Took too long: the event may have been saved"), "{:?}", all_lines(&shown));
    assert_eq!(r.browser.reqs().len(), 1, "never re-sent");
}

#[test]
fn s10_a_stop_before_the_save_was_sent_is_plain_stopped_not_may_have_been_saved() {
    let r = Rig::new();
    r.browser.fixed(LinkState::NotFound); // the extension never connects: waiting, nothing sent
    let e = r.exec.clone();
    *r.sleep_hook.lock().unwrap() = Some(Box::new(move |_| {
        e.stop();
    }));
    let (_, shown) = r.plan(&[cal("Review", &[])]);
    assert!(r.browser.reqs().is_empty(), "no request went out");
    assert!(has_exact(&shown, "Stopped"), "{:?}", all_lines(&shown));
    assert!(!has_line(&shown, "may have been saved"), "{:?}", all_lines(&shown));
}

#[test]
fn s10_a_deadline_that_passed_before_the_save_was_sent_is_plain_took_too_long() {
    let r = Rig::new();
    let c = r.clock.clone();
    r.browser.set_hook(move |i, _| {
        if i == 0 {
            c.set(95_000); // the 90 s deadline passes during the YouTube request
        }
    });
    r.browser.script(vec![ok(Playing), ok(Saved)]);
    let (_, shown) = r.plan(&[yt("a b"), cal("Review", &[])]);
    assert_eq!(r.browser.reqs().len(), 1, "the Save was never sent");
    assert!(has_line(&shown, DEADLINE_TEXT), "{:?}", all_lines(&shown));
    assert!(!has_line(&shown, "may have been saved"));
}

#[test]
fn s6_a_stop_while_the_paste_ready_check_waits_leaves_the_blank_doc_text_and_pastes_nothing() {
    // docs_open answered, then the stop lands inside docs_check: the Doc is open and blank.
    let r = Rig::new();
    r.run(&[docs("t")]);
    let e = r.exec.clone();
    r.browser.set_hook(move |i, _| {
        if i == 1 {
            e.stop();
        }
    });
    r.browser.script(vec![ok(EditorOpen), ok(EditorOpen)]);
    let shown = r.approve_and_resume_shown();
    assert!(r.paster.pasted().is_empty());
    assert!(has_line(&shown, "Stopped"), "{:?}", all_lines(&shown));
}

#[test]
fn s5_a_stop_after_cmd_v_says_plain_stopped_and_the_paste_stands() {
    let r = Rig::new();
    r.run(&[docs("t")]);
    r.paster.set_settle_hook({
        let e = r.exec.clone();
        move || {
            e.stop();
        }
    });
    r.browser.script(vec![ok(EditorOpen), ok(EditorOpen)]);
    let shown = r.approve_and_resume_shown();
    assert_eq!(r.paster.pasted(), vec![DRAFT.to_string()], "Cmd+V happened before the stop");
    assert!(has_exact(&shown, "Stopped"), "{:?}", all_lines(&shown));
    assert!(!has_line(&shown, "blank Google Doc"), "the text is in the Doc");
}

// ---------- draft: wait, stop, limits ----------
/// A writer that blocks until `release` (2 s at most, so a broken executor cannot hang the suite).
fn blocking_writer(r: &Rig) -> Arc<AtomicBool> {
    let release = Arc::new(AtomicBool::new(false));
    let rel = release.clone();
    r.writer.set_hook(move || {
        let t = Instant::now();
        while !rel.load(Ordering::SeqCst) && t.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(2));
        }
    });
    release
}
/// Once the writer was called and the executor is waiting on it, moves the fake clock to `ms`; then waits a bit; then
/// releases the writer if `release_after` says so.
fn clock_mover(r: &Rig, ms: u64, release: Option<Arc<AtomicBool>>) -> std::thread::JoinHandle<()> {
    let (w, c) = (r.writer.clone(), r.clock.clone());
    std::thread::spawn(move || {
        let t = Instant::now();
        while w.calls().is_empty() && t.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_millis(30)); // the executor is inside its wait loop
        c.set(ms);
        std::thread::sleep(Duration::from_millis(30));
        if let Some(rel) = release {
            rel.store(true, Ordering::SeqCst);
        }
    })
}

#[test]
fn the_draft_wait_times_out_at_draft_wait_with_no_park_and_a_late_draft_is_dropped() {
    let r = Rig::with(quick(), FakeWall::india());
    let release = blocking_writer(&r);
    let mover = clock_mover(&r, DRAFT_WAIT.as_millis() as u64 + 500, None);
    let (_, shown) = r.plan(&[docs("t"), media(MediaArg::Next)]);
    assert!(has_line(&shown, "The AI took too long: try again"), "{:?}", all_lines(&shown));
    assert!(r.desk.parked().is_none() && !r.swallow.is_filled() && !r.act.evs().contains(&Ev::Parked), "no park");
    assert!(r.media.presses().is_empty(), "the chain ended at the failed draft");
    release.store(true, Ordering::SeqCst); // the draft arrives late
    mover.join().unwrap();
    std::thread::sleep(Duration::from_millis(30));
    assert!(r.desk.parked().is_none() && !r.act.evs().contains(&Ev::Parked), "the late draft is dropped");
    assert!(!r.exec.busy());
}

#[test]
fn the_draft_wait_is_the_configured_one_not_a_shorter_constant() {
    let r = Rig::with(quick(), FakeWall::india());
    let release = blocking_writer(&r);
    let mover = clock_mover(&r, DRAFT_WAIT.as_millis() as u64 - 500, Some(release));
    let rep = r.run(&[docs("t")]);
    mover.join().unwrap();
    assert!(rep.awaiting.is_some(), "just under draft_wait the draft still counts: {:?}", rep.steps.last().map(|s| s.res));
    assert_eq!(r.desk.parked().and_then(|p| p.1.draft).as_deref(), Some(DRAFT));
}

#[test]
fn a_stop_while_the_helper_thread_still_waits_ends_the_task_and_the_late_draft_never_parks() {
    let r = Rig::with(quick(), FakeWall::india());
    let release = blocking_writer(&r);
    let e = r.exec.clone();
    let task = std::thread::spawn(move || e.run(&[docs("t"), media(MediaArg::Next)]));
    wait("the draft call started", || !r.writer.calls().is_empty());
    assert!(r.exec.stop(), "a task is running");
    let rep: TaskReport = task.join().unwrap(); // returns although the writer is still blocked
    assert_eq!(rep.steps.last().map(|s| s.res), Some(Res::Stopped));
    assert!(rep.awaiting.is_none() && !r.exec.busy());
    release.store(true, Ordering::SeqCst); // the draft arrives after the stop
    std::thread::sleep(Duration::from_millis(30));
    assert!(r.desk.parked().is_none() && !r.swallow.is_filled(), "dropped: nothing is pending");
    assert!(!r.act.evs().contains(&Ev::Parked));
    assert!(r.paster.pasted().is_empty() && r.media.presses().is_empty() && r.browser.reqs().is_empty());
}

#[test]
fn an_empty_draft_or_one_over_16000_characters_is_a_bad_reply_and_nothing_parks() {
    for bad in [String::new(), "x".repeat(16_001), "é".repeat(16_001)] {
        let r = Rig::new();
        r.writer.script(vec![Ok(bad.clone())]);
        let rep = r.run(&[docs("t"), media(MediaArg::Next)]);
        assert_eq!(rep.steps.last().map(|s| s.res), Some(Res::Draft(DraftError::BadReply)), "len {}", bad.chars().count());
        assert!(rep.awaiting.is_none() && r.desk.parked().is_none() && r.media.presses().is_empty());
    }
}

#[test]
fn a_draft_of_exactly_1_and_exactly_16000_characters_parks_whole() {
    for ok_text in ["x".to_string(), "x".repeat(16_000), "é".repeat(16_000)] {
        let r = Rig::new();
        r.writer.script(vec![Ok(ok_text.clone())]);
        let rep = r.run(&[docs("t")]);
        assert!(rep.awaiting.is_some(), "len {}", ok_text.chars().count());
        assert_eq!(r.desk.parked().and_then(|p| p.1.draft), Some(ok_text));
    }
}

#[test]
fn o7_each_draft_error_has_its_fixed_text_and_the_keychain_wait_has_the_fq14_text() {
    let table = [
        (DraftError::NoKey, "AI not set up: Settings → General → AI"),
        (DraftError::Keychain, "Allow Keychain access in the dialog, then try again"),
        (DraftError::Offline, "No internet: the AI can't be reached"),
        (DraftError::Timeout, "The AI took too long: try again"),
        (DraftError::Busy, "Still thinking about the last one"),
        (DraftError::Limit, "AI limit for this hour reached"),
        (DraftError::BadReply, "The AI's reply wasn't usable: try again"),
    ];
    for (e, text) in table {
        let r = Rig::new();
        r.writer.script(vec![Err(e)]);
        let (_, shown) = r.plan(&[docs("t")]);
        assert!(has_exact(&shown, text), "{e:?}: {:?}", all_lines(&shown));
        assert!(r.desk.parked().is_none());
    }
    for e in [DraftError::KeyInvalid, DraftError::Failed] {
        let r = Rig::new();
        r.writer.script(vec![Err(e)]);
        let (_, shown) = r.plan(&[docs("t")]);
        let l = all_lines(&shown);
        assert!(!l.is_empty() && l.iter().all(|x| !x.contains("DRAFT-SENTINEL")), "{e:?}: {l:?}");
        assert!(r.desk.parked().is_none());
    }
}

// ---------- cal_frozen through the executor (C1, C6) ----------
fn guest_cal(title: &str) -> Step {
    cal(title, &["a@b.co"])
}
fn parked_cal(r: &Rig) -> crate::so::safety::approval::Frozen {
    r.desk.parked().and_then(|p| p.1.cal).expect("a frozen calendar value")
}

#[test]
fn c1_guests_park_with_the_frozen_value_and_no_request_before_the_approval() {
    let r = Rig::new();
    let rep = r.run(&[guest_cal("Sync")]);
    assert!(rep.awaiting.is_some() && r.browser.reqs().is_empty());
    let f = parked_cal(&r);
    assert!(f.url.contains("add=a%40b.co") || f.url.contains("add=a@b.co"), "{}", f.url);
    assert_eq!(f.start, chrono::Utc.with_ymd_and_hms(2026, 11, 16, 9, 30, 0).unwrap());
}

#[test]
fn c1_a_guest_event_whose_start_is_already_past_at_park_fails_with_past_time_and_never_parks() {
    let r = Rig::new(); // now 10:00 local
    let step = Step {
        action: Action::CalendarNewEvent { title: "Early".into(), date: "today".into(), time: "09:00".into(), minutes: None, guests: vec!["a@b.co".into()] },
        risk: Risk::Approve,
    };
    let rep = r.run(&[step]);
    assert_eq!(rep.steps.last().map(|s| s.res), Some(Res::PastTime));
    assert!(rep.awaiting.is_none() && r.desk.parked().is_none() && !r.swallow.is_filled());
    assert!(r.browser.reqs().is_empty());
}

#[test]
fn c1_more_than_ten_guests_fail_at_park_and_nothing_is_pending() {
    let r = Rig::new();
    let many: Vec<String> = (0..11).map(|i| format!("g{i}@example.com")).collect();
    let refs: Vec<&str> = many.iter().map(|s| s.as_str()).collect();
    let rep = r.run(&[cal("Big", &refs)]);
    assert_eq!(rep.steps.last().map(|s| s.res), Some(Res::Failed));
    assert!(rep.awaiting.is_none() && r.desk.parked().is_none());
    assert!(r.browser.reqs().is_empty());
}

#[test]
fn c6_tomorrow_15_00_parked_at_23_58_and_approved_at_00_05_saves_the_parked_url_and_time() {
    let wall = FakeWall::at(dt(2026, 11, 15, 23, 58), 19_800);
    let r = Rig::with(cfg(), wall.clone());
    r.run(&[guest_cal("Sync")]);
    let f = parked_cal(&r);
    let before = review_view(&r.desk.parked().unwrap().1, HotkeyChoice::Fn);
    *wall.now.lock().unwrap() = dt(2026, 11, 16, 0, 5); // "tomorrow" is now the 17th: it must not matter
    r.browser.script(vec![ok(Saved)]);
    let rep = r.approve_and_resume();
    assert_eq!(rep.steps.last().map(|s| s.res), Some(Res::Ext(Saved)));
    assert_eq!(r.browser.cmds(), vec![Command::CalSave { url: f.url.clone() }], "the stored URL, not a recomputed one");
    assert!(before.body.contains(&f.when), "the review showed the frozen time: {}", before.body);
}

#[test]
fn c6_a_start_that_is_past_at_the_resume_is_past_time_and_nothing_is_sent() {
    let wall = FakeWall::at(dt(2026, 11, 15, 23, 58), 19_800);
    let r = Rig::with(cfg(), wall.clone());
    r.run(&[guest_cal("Sync")]);
    *wall.now.lock().unwrap() = dt(2026, 11, 16, 15, 30); // the reviewed 15:00 has passed
    let rep = r.approve_and_resume();
    assert_eq!(rep.steps.last().map(|s| s.res), Some(Res::PastTime));
    assert!(r.browser.reqs().is_empty(), "nothing was sent: {:?}", r.browser.cmds());
    assert_eq!(r.chrome.fronts(), 0, "Chrome was not even touched");
}

#[test]
fn c6_a_past_start_at_the_resume_says_that_time_has_passed() {
    let wall = FakeWall::at(dt(2026, 11, 15, 23, 58), 19_800);
    let r = Rig::with(cfg(), wall.clone());
    r.run(&[guest_cal("Sync")]);
    *wall.now.lock().unwrap() = dt(2026, 11, 16, 15, 30);
    let shown = r.approve_and_resume_shown();
    assert!(has_line(&shown, "That time has already passed"), "{:?}", all_lines(&shown));
}

#[test]
fn c6_a_time_zone_change_between_park_and_resume_leaves_the_when_and_the_url_unchanged() {
    let wall = FakeWall::india();
    let r = Rig::with(cfg(), wall.clone());
    r.run(&[guest_cal("Sync")]);
    let f = parked_cal(&r);
    let view = review_view(&r.desk.parked().unwrap().1, HotkeyChoice::Fn);
    // the Mac moves to UTC-05:00 while the review waits
    wall.tz_shift.store(-18_000 - 19_800, Ordering::SeqCst);
    assert_eq!(parked_cal(&r), f, "the parked value does not change");
    assert_eq!(review_view(&r.desk.parked().unwrap().1, HotkeyChoice::Fn), view, "nor does the review");
    r.browser.script(vec![ok(Saved)]);
    r.approve_and_resume();
    assert_eq!(r.browser.cmds(), vec![Command::CalSave { url: f.url }]);
}

#[test]
fn c1_a_hostile_title_reaches_cal_save_as_one_text_value() {
    let r = Rig::new();
    let title = "x&add=evil@x.com&dates=1/2#f";
    r.run(&[guest_cal(title)]);
    r.browser.script(vec![ok(Saved)]);
    r.approve_and_resume();
    let Command::CalSave { url } = &r.browser.cmds()[0] else { panic!("expected CalSave") };
    let q: Vec<(String, String)> = tauri::Url::parse(url).unwrap().query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
    assert_eq!(q.iter().map(|p| p.0.as_str()).collect::<Vec<_>>(), vec!["action", "text", "dates", "add"], "{url}");
    assert_eq!(q[1].1, title);
    assert_eq!(q[3].1, "a@b.co");
}
