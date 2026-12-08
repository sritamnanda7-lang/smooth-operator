// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 7a A1-A17: the approval `Desk` (one pending approval, epoch, expiry, swallow set, restore). Injected clock,
//! fake swallow set and activity log, no threads waited on. Plan: draft/step-7a-plan.md (d), (f), FQ5.
//!
//! Not testable through the 7a stubs (reported): the review being re-shown or hidden (A3, A10, A14: `Desk::new`
//! takes no panel; that is `Controls`), the "Finishing the last task first" text (A9: `Controls`), and a failed
//! `so-resume` spawn (A10: `Controls`).
use super::exec_support::*;
use super::rules_support::FakeClock;
use crate::so::brain::plan::Step;
use crate::so::safety::activity::Ev;
use crate::so::safety::approval::{ChordKey, Decision, Desk, Parked, Why};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

struct D {
    desk: Arc<Desk>,
    clock: Arc<FakeClock>,
    swallow: Arc<FakeSwallow>,
    act: Arc<FakeActivity>,
    busy: Arc<AtomicBool>,
}
fn d() -> D {
    let clock = FakeClock::new();
    let (swallow, act, busy) = (FakeSwallow::new(), FakeActivity::new(), Arc::new(AtomicBool::new(false)));
    let b2 = busy.clone();
    let desk = Desk::new(approval_cfg(), clock.clone(), swallow.clone(), act.clone(), Arc::new(move || b2.load(Ordering::SeqCst)));
    D { desk, clock, swallow, act, busy }
}
fn parked_with(steps: Vec<Step>, draft: &str, task: u32) -> Parked {
    Parked { steps, at: 0, draft: Some(draft.to_string()), cal: None, retries: 0, task }
}
fn docs_parked(draft: &str) -> Parked {
    parked_with(vec![docs("WWII")], draft, 7)
}
impl D {
    fn now(&self) -> u64 {
        elapsed_ms(&self.clock)
    }
    /// The review goes on screen now; a press that began `arm` ms later is decided 50 ms after that.
    fn press(&self, id: u64, key: ChordKey, arm: u64) -> Decision {
        self.desk.shown(id);
        let began = self.clock.at(self.now() + arm);
        self.clock.set(self.now() + arm + 50);
        self.desk.chord(key, began)
    }
    fn at_least(&self, ms: u64) {
        self.clock.set(ms);
    }
    fn granted(&self, id: u64) -> crate::so::safety::approval::Grant {
        match self.press(id, ChordKey::Enter, 700) {
            Decision::Granted(g) => g,
            Decision::Skipped { .. } => panic!("Skipped, not Granted"),
            Decision::Ignored(w) => panic!("Ignored({w:?}), not Granted"),
        }
    }
}
fn ignored(dec: &Decision) -> Option<&Why> {
    match dec {
        Decision::Ignored(w) => Some(w),
        _ => None,
    }
}

// ---------- A1 / A2 ----------
#[test]
fn a1_park_shown_press_after_700_ms_is_granted_once_then_none_pending() {
    let d = d();
    let id = d.desk.park(docs_parked(DRAFT));
    assert!(d.swallow.is_filled(), "park fills the swallow set");
    let g = d.granted(id);
    assert_eq!(g.id(), id);
    assert_eq!(g.parked().draft.as_deref(), Some(DRAFT), "the pasted text comes only from Parked");
    assert!(!d.swallow.is_filled(), "decided: the set is emptied");
    assert!(d.act.evs().contains(&Ev::Approved));
    let again = d.press(id, ChordKey::Enter, 700);
    assert_eq!(ignored(&again), Some(&Why::NonePending), "single use");
    assert!(d.desk.parked().is_none());
}

#[test]
fn a2_a_press_that_began_699_ms_after_the_review_was_shown_is_held() {
    let d = d();
    let id = d.desk.park(docs_parked(DRAFT));
    let dec = d.press(id, ChordKey::Enter, 699);
    assert_eq!(ignored(&dec), Some(&Why::Held));
    assert!(d.desk.parked().is_some(), "still pending");
    assert!(d.swallow.is_filled(), "and still swallowed");
    // exactly 700 ms counts
    d.desk.shown(id);
    let began = d.clock.at(d.now() + 700);
    d.at_least(d.now() + 760);
    assert!(matches!(d.desk.chord(ChordKey::Enter, began), Decision::Granted(_)));
}

// ---------- A3 / A15 ----------
#[test]
fn a3_hidden_and_pending_is_not_visible_the_set_stays_filled_and_esc_does_not_skip() {
    let d = d();
    let id = d.desk.park(docs_parked(DRAFT));
    d.desk.shown(id);
    d.desk.hidden();
    d.at_least(5000);
    let began = d.clock.at(4000);
    for key in [ChordKey::Enter, ChordKey::Esc] {
        let dec = d.desk.chord(key, began);
        assert_eq!(ignored(&dec), Some(&Why::NotVisible), "{key:?} on a covered review only brings it back");
    }
    assert!(d.desk.parked().is_some(), "the approval is not decided");
    assert!(d.swallow.is_filled(), "the keys stay swallowed while the review is covered");
    assert!(!d.act.evs().contains(&Ev::Skipped) && !d.act.evs().contains(&Ev::Approved));
}

#[test]
fn a15_right_cmd_style_pending_and_hidden_never_approves_whatever_the_hotkey() {
    // The desk does not know the hotkey; "pending + hidden" is the same decision for Fn and Right Cmd.
    let d = d();
    let id = d.desk.park(docs_parked(DRAFT));
    d.desk.shown(id);
    d.desk.hidden();
    d.at_least(9000);
    assert_eq!(ignored(&d.desk.chord(ChordKey::Enter, d.clock.at(8000))), Some(&Why::NotVisible));
    assert!(d.swallow.is_filled());
}

// ---------- A4 ----------
#[test]
fn a4_a_newer_approval_replaces_the_older_and_the_set_stays_filled() {
    let d = d();
    let old = d.desk.park(docs_parked("OLD-DRAFT"));
    let new = d.desk.park(docs_parked("NEW-DRAFT"));
    assert_ne!(old, new);
    let (id, p) = d.desk.parked().expect("one pending");
    assert_eq!((id, p.draft.as_deref()), (new, Some("NEW-DRAFT")));
    assert!(d.act.evs().contains(&Ev::Replaced));
    assert!(d.swallow.is_filled(), "the set stays filled across a replace");
    let g = d.granted(new);
    assert_eq!(g.parked().draft.as_deref(), Some("NEW-DRAFT"));
    // the old id can no longer be approved
    assert_eq!(ignored(&d.press(old, ChordKey::Enter, 700)), Some(&Why::NonePending));
}

// ---------- A5 / A14 ----------
#[test]
fn a5_after_600_s_a_press_is_expired_and_the_set_is_emptied() {
    let d = d();
    let id = d.desk.park(docs_parked(DRAFT));
    d.at_least(600_001);
    let dec = d.press(id, ChordKey::Enter, 700);
    assert_eq!(ignored(&dec), Some(&Why::Expired));
    assert!(!d.swallow.is_filled(), "an expired approval stops swallowing");
    assert!(d.desk.parked().is_none());
    assert!(d.act.evs().contains(&Ev::Expired));
}

#[test]
fn a14_the_ttl_with_no_key_press_empties_the_set_from_expire_due() {
    let d = d();
    d.desk.park(docs_parked(DRAFT));
    d.at_least(100_000);
    assert!(!d.desk.expire_due(), "not due yet");
    assert!(d.swallow.is_filled());
    d.at_least(600_001);
    assert!(d.desk.expire_due(), "due: the timer thread empties the set");
    assert!(!d.swallow.is_filled());
    assert!(d.desk.parked().is_none());
    assert!(d.act.evs().contains(&Ev::Expired));
    assert!(!d.desk.expire_due(), "nothing left to expire");
}

// ---------- A6 ----------
#[test]
fn a6_esc_skips_with_the_not_run_count_and_empties_the_set() {
    let d = d();
    let id = d.desk.park(parked_with(vec![docs("WWII"), media(crate::so::brain::plan::MediaArg::Next)], DRAFT, 3));
    match d.press(id, ChordKey::Esc, 700) {
        Decision::Skipped { not_run, line } => {
            assert_eq!(not_run, 1, "the step after the skipped one");
            assert!(line.starts_with("Skipped"), "{line}");
        }
        Decision::Granted(_) => panic!("Granted"),
        Decision::Ignored(w) => panic!("Ignored({w:?})"),
    }
    assert!(!d.swallow.is_filled());
    assert!(d.desk.parked().is_none());
    assert!(d.act.evs().contains(&Ev::Skipped));
}

// ---------- A7 ----------
#[test]
fn a7_a_recomputed_risk_that_is_not_approve_is_denied_and_logged() {
    let d = d();
    // a parked step whose recomputed op_risk is Safe (a forged or corrupted park)
    let id = d.desk.park(parked_with(vec![yt("a b")], "x", 4));
    let dec = d.press(id, ChordKey::Enter, 700);
    assert_eq!(ignored(&dec), Some(&Why::RiskChanged));
    assert!(d.act.evs().contains(&Ev::Denied));
    assert!(!d.act.evs().contains(&Ev::Approved));
}

// ---------- A8 ----------
#[test]
fn a8_clear_returns_whether_something_was_pending_and_empties_the_set() {
    let d = d();
    assert!(!d.desk.clear(), "nothing pending");
    d.desk.park(docs_parked(DRAFT));
    assert!(d.swallow.is_filled());
    assert!(d.desk.clear(), "an approval was dropped");
    assert!(!d.swallow.is_filled());
    assert!(d.desk.parked().is_none());
    assert!(!d.desk.clear());
}

// ---------- A9 ----------
#[test]
fn a9_busy_and_visible_is_ignored_busy_and_stays_pending_then_a_free_executor_approves() {
    let d = d();
    let id = d.desk.park(docs_parked(DRAFT));
    d.busy.store(true, Ordering::SeqCst);
    let dec = d.press(id, ChordKey::Enter, 700);
    assert_eq!(ignored(&dec), Some(&Why::Busy));
    assert!(d.desk.parked().is_some());
    assert!(d.swallow.is_filled(), "still swallowed");
    d.busy.store(false, Ordering::SeqCst);
    assert!(matches!(d.press(id, ChordKey::Enter, 700), Decision::Granted(_)), "a new press after the executor is free approves");
}

// ---------- A10 ----------
#[test]
fn a10_restore_in_the_same_epoch_keeps_the_id_and_the_original_expiry_and_refills_the_set() {
    let d = d();
    let id = d.desk.park(docs_parked(DRAFT));
    d.at_least(300_000);
    let g = d.granted(id);
    assert!(!d.swallow.is_filled());
    let fills = d.swallow.fills();
    assert!(d.desk.restore(g), "same epoch");
    assert!(d.swallow.is_filled(), "restore re-fills the swallow set");
    assert!(d.swallow.fills() > fills);
    let (rid, p) = d.desk.parked().expect("pending again");
    assert_eq!((rid, p.draft.as_deref()), (id, Some(DRAFT)));
    // it can be approved again (single use again)
    let g2 = d.granted(id);
    assert_eq!(g2.id(), id);
    assert!(d.desk.restore(g2));
    // the expiry is the ORIGINAL one (600 s from the park), not restarted at the restore
    d.at_least(600_001);
    let dec = d.press(id, ChordKey::Enter, 700);
    // The desk's own expiry thread may see the advanced clock first (it was nudged by the restore): then the press finds
    // nothing pending. Either way the approval is dead, logged as expired, and the keys are free.
    assert!(matches!(ignored(&dec), Some(Why::Expired | Why::NonePending)), "a restore must not extend the approval");
    assert!(d.act.evs().contains(&Ev::Expired), "{:?}", d.act.evs());
    assert!(!d.swallow.is_filled() && d.desk.parked().is_none());
}

// ---------- A11 ----------
#[test]
fn a11_activity_rows_carry_integers_only_the_task_number_and_the_action_code() {
    let d = d();
    let id = d.desk.park(parked_with(vec![docs("a topic with sentinel words")], "DRAFT BODY sentinel", 7));
    let _g = d.granted(id);
    let rows = d.act.rows();
    assert!(rows.len() >= 2, "Parked and Approved rows: {rows:?}");
    for (ev, task, act, _op, _res) in &rows {
        assert_eq!(*task, 7, "{ev:?}");
        assert_eq!(*act, 6, "{ev:?}: DocsNew is action code 6");
    }
    let evs: Vec<Ev> = rows.iter().map(|r| r.0).collect();
    assert!(evs.contains(&Ev::Parked) && evs.contains(&Ev::Approved), "{evs:?}");
}

// ---------- A12 / A13 ----------
#[test]
fn a12_a_press_that_began_before_the_review_was_shown_never_approves() {
    let d = d();
    let id = d.desk.park(docs_parked(DRAFT));
    d.at_least(1000);
    let began = d.clock.at(900);
    d.desk.shown(id);
    d.at_least(2500);
    assert!(ignored(&d.desk.chord(ChordKey::Enter, began)).is_some(), "the key was already down when the review appeared");
    assert!(d.desk.parked().is_some());
    assert!(!d.act.evs().contains(&Ev::Approved));
}

#[test]
fn a13_a_second_chord_in_the_press_that_skipped_does_nothing() {
    let d = d();
    let id = d.desk.park(docs_parked(DRAFT));
    d.desk.shown(id);
    let began = d.clock.at(d.now() + 700);
    d.at_least(d.now() + 760);
    assert!(matches!(d.desk.chord(ChordKey::Esc, began), Decision::Skipped { .. }));
    // same press, Enter now: nothing pending
    assert_eq!(ignored(&d.desk.chord(ChordKey::Enter, began)), Some(&Why::NonePending));
    // and a NEW approval is not approved by that old press either
    let id2 = d.desk.park(docs_parked("SECOND"));
    d.desk.shown(id2);
    d.at_least(d.now() + 100);
    assert!(ignored(&d.desk.chord(ChordKey::Enter, began)).is_some(), "the old press began before the new review");
    assert!(!d.act.evs().contains(&Ev::Approved));
}

// ---------- A16 / A17 ----------
#[test]
fn a16_clear_between_granted_and_restore_makes_restore_false_and_logs_stopped() {
    let d = d();
    let id = d.desk.park(docs_parked(DRAFT));
    let g = d.granted(id);
    d.desk.clear();
    assert!(!d.desk.restore(g), "the epoch moved: the grant is dropped");
    assert!(d.desk.parked().is_none());
    assert!(!d.swallow.is_filled());
    assert!(d.act.evs().contains(&Ev::Stopped), "{:?}", d.act.evs());
}

#[test]
fn a17_park_between_granted_and_restore_drops_the_old_grant_and_keeps_the_new_approval() {
    let d = d();
    let old = d.desk.park(docs_parked("OLD"));
    let g = d.granted(old);
    let new = d.desk.park(docs_parked("NEW"));
    assert!(!d.desk.restore(g), "the old grant is dropped");
    let (id, p) = d.desk.parked().expect("the new approval is intact");
    assert_eq!((id, p.draft.as_deref()), (new, Some("NEW")));
    assert!(d.swallow.is_filled());
    assert!(d.act.evs().contains(&Ev::Replaced), "{:?}", d.act.evs());
    assert!(matches!(d.press(new, ChordKey::Enter, 700), Decision::Granted(_)), "and it can still be approved");
}
