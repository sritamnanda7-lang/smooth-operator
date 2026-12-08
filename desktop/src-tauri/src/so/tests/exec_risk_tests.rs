// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 6 R1-R4 migrated to the 7a shapes: the op table and the risk gate. R1/R2 are pure; R3/R4 run the
//! executor with fakes. The executor must recompute risk from the action (`op_risk`) and never read `Step.risk`.
//! 7a changes: DocsNew = [DocsDraft Safe, DocsOpen Approve, DocsPaste Approve]; Calendar = [CalendarSave]
//! (Approve iff guests); `Tail` is gone (a risky step parks); `StepResult` is `{op, res}`.
use super::exec_support::*;
use crate::so::brain::plan::{op_risk, ops_of, risk_of, Action, MediaArg, OpKind, Risk, Step};
use crate::so::exec::{Res, StepResult};
use crate::so::link::protocol::{Command, ResultCode};
use crate::so::rules::phrase::MediaKey;

fn all_actions() -> Vec<Action> {
    vec![
        Action::OpenApp { name: "Notes".into() },
        Action::SwitchApp { name: "Notes".into() },
        Action::Media { key: MediaArg::Next },
        Action::OpenUrl { url: "https://example.com/".into() },
        Action::WebSearch { query: "cats".into() },
        Action::YoutubePlay { query: "Blinding Lights".into() },
        Action::DocsNew { topic: "WWII".into(), words: None },
        Action::CalendarNewEvent { title: "T".into(), date: "tomorrow".into(), time: "15:00".into(), minutes: None, guests: vec![] },
    ]
}
fn cal_guests() -> Action {
    Action::CalendarNewEvent { title: "T".into(), date: "tomorrow".into(), time: "15:00".into(), minutes: None, guests: vec!["a@b.co".into()] }
}

// ---------- R1 ----------
#[test]
fn r1_ops_of_lists_the_fixed_ops_for_all_eight_actions() {
    use OpKind::*;
    let want: [&[OpKind]; 8] = [&[AppOpen], &[AppSwitch], &[MediaKey], &[OpenUrl], &[WebSearch], &[YoutubePlay], &[DocsDraft, DocsOpen, DocsPaste], &[CalendarSave]];
    let actions = all_actions();
    assert_eq!(actions.len(), 8);
    for (a, w) in actions.iter().zip(want) {
        assert_eq!(ops_of(a), w, "{a:?}");
    }
    assert_eq!(ops_of(&cal_guests()), &[CalendarSave], "guests change the risk, not the op list");
}

// ---------- R2 ----------
#[test]
fn r2_op_risk_table() {
    use OpKind::*;
    let docs = Action::DocsNew { topic: "t".into(), words: None };
    assert_eq!(op_risk(DocsDraft, &docs), Risk::Safe, "drafting only reads the AI");
    assert_eq!(op_risk(DocsOpen, &docs), Risk::Approve, "7a: the step-6 exception is gone, opening the Doc needs the OK");
    assert_eq!(op_risk(DocsPaste, &docs), Risk::Approve);
    let cal = &all_actions()[7];
    assert_eq!(op_risk(CalendarSave, cal), Risk::Safe, "no guests: Save runs without approval");
    assert_eq!(op_risk(CalendarSave, &cal_guests()), Risk::Approve, "guests: Save needs approval");
}

#[test]
fn r2_every_op_of_every_action_matches_the_table_and_risk_of_is_unchanged() {
    for a in all_actions().iter().chain(std::iter::once(&cal_guests())) {
        for op in ops_of(a) {
            let want = match op {
                OpKind::DocsOpen | OpKind::DocsPaste => Risk::Approve,
                OpKind::CalendarSave => risk_of(a),
                _ => Risk::Safe,
            };
            assert_eq!(op_risk(*op, a), want, "{op:?} of {a:?}");
        }
    }
    assert_eq!(risk_of(&Action::DocsNew { topic: "t".into(), words: None }), Risk::Approve, "J-tests unchanged");
    assert_eq!(risk_of(&cal_guests()), Risk::Approve);
    assert_eq!(risk_of(&all_actions()[7]), Risk::Safe);
    assert_eq!(risk_of(&all_actions()[5]), Risk::Safe);
}

// ---------- R3 ----------
#[test]
fn r3_a_forged_safe_docs_step_drafts_then_parks_and_never_opens_the_doc() {
    let r = Rig::new();
    let forged = Step { action: Action::DocsNew { topic: "WWII".into(), words: Some(300) }, risk: Risk::Safe };
    let rep = r.run(&[forged]);
    assert_eq!(r.writer.calls(), vec![("WWII".to_string(), 300)], "the draft is Safe: it runs");
    assert!(r.browser.cmds().is_empty(), "docs_open is Approve (op_risk), whatever Step.risk says");
    assert!(rep.awaiting.is_some(), "the task is parked");
    assert!(r.paster.pasted().is_empty());
}

#[test]
fn r3_a_forged_safe_calendar_with_guests_parks_and_without_guests_runs_despite_a_forged_approve() {
    let r = Rig::new();
    let forged = Step { action: cal_guests(), risk: Risk::Safe };
    let rep = r.run(&[forged]);
    assert!(rep.awaiting.is_some(), "guests: parked");
    assert!(r.browser.cmds().is_empty(), "no cal_save before the approval");
    // The other way round: a forged Approve on a no-guest event must not add approval.
    let r2 = Rig::new();
    r2.browser.script(vec![ok(ResultCode::Saved)]);
    let plain = Step { action: all_actions().remove(7), risk: Risk::Approve };
    let rep = r2.run(&[plain]);
    assert!(rep.awaiting.is_none(), "no guests: nothing to approve");
    assert!(matches!(r2.browser.cmds()[..], [Command::CalSave { .. }]), "{:?}", r2.browser.cmds());
    assert_eq!(rep.steps.last().map(|s| s.res), Some(Res::Ext(ResultCode::Saved)));
}

#[test]
fn r3_a_forged_blocked_risk_on_a_safe_action_does_not_stop_it() {
    let r = Rig::new();
    r.browser.script(vec![ok(ResultCode::Playing)]);
    let rep = r.run(&[Step { action: Action::YoutubePlay { query: "x y".into() }, risk: Risk::Blocked }]);
    assert_eq!(rep.steps, vec![StepResult { op: OpKind::YoutubePlay, res: Res::Ext(ResultCode::Playing) }]);
}

// ---------- R4 ----------
#[test]
fn r4_open_url_and_web_search_are_not_yet_with_no_chrome_and_no_request_and_the_next_step_runs() {
    let r = Rig::new();
    let steps = [open_url("https://example.com/a"), web_search("cats"), media(MediaArg::Next)];
    let rep = r.run(&steps);
    assert_eq!(rep.steps.len(), 3, "all three steps ran to a result: the chain continues past NotYet");
    assert_eq!(rep.steps[0], StepResult { op: OpKind::OpenUrl, res: Res::NotYet });
    assert_eq!(rep.steps[1], StepResult { op: OpKind::WebSearch, res: Res::NotYet });
    assert_eq!(rep.steps[2].op, OpKind::MediaKey);
    assert_eq!(rep.steps[2].res, Res::Done);
    assert_eq!(r.chrome.fronts(), 0, "Chrome is not touched");
    assert!(r.browser.reqs().is_empty(), "no request");
    assert_eq!(r.media.presses(), vec![MediaKey::Next], "the next step still ran");
    assert_eq!(rep.not_run, 0);
}
