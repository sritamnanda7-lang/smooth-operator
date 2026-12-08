// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 7a K1-K5 (risk table, gate) and B1-B5 (block list). Numbers and texts follow draft/step-7a-plan.md
//! (Planner decisions (a), (b), (k); FQ6). Fakes only.
use super::brain_support::*;
use super::exec_support::*;
use super::rules_support::{captured, in_child, info, install_capture, run_isolated, settle, wait, FakeClock as SinkClock, FakeRouter, Log};
use crate::so::brain::plan::{ops_of, risk_of, Action, MediaArg, Risk, Step};
use crate::so::rules::Route;
use crate::so::safety::activity::Ev;
use crate::so::safety::risk::{blocked_request, gate, op_risk, Gate, OpKind, BLOCKED_TEXT, BLOCK_TERMS};
use crate::so::link::protocol::{Command, ResultCode};
use std::sync::atomic::Ordering;
use std::sync::Arc;

fn cal_action(guests: &[&str]) -> Action {
    Action::CalendarNewEvent {
        title: "T".into(),
        date: "tomorrow".into(),
        time: "15:00".into(),
        minutes: None,
        guests: guests.iter().map(|g| g.to_string()).collect(),
    }
}
fn eight_actions() -> Vec<Action> {
    vec![
        Action::OpenApp { name: "Notes".into() },
        Action::SwitchApp { name: "Notes".into() },
        Action::Media { key: MediaArg::Next },
        Action::OpenUrl { url: "https://example.com/".into() },
        Action::WebSearch { query: "cats".into() },
        Action::YoutubePlay { query: "Blinding Lights".into() },
        Action::DocsNew { topic: "WWII".into(), words: None },
        cal_action(&[]),
    ]
}

// ---------- K1 ----------
#[test]
fn k1_op_risk_for_every_op_kind() {
    use OpKind::*;
    let docs = Action::DocsNew { topic: "t".into(), words: None };
    let all = [AppOpen, AppSwitch, MediaKey, YoutubePlay, DocsDraft, DocsOpen, DocsPaste, CalendarSave, OpenUrl, WebSearch];
    for op in all {
        let want = match op {
            DocsOpen | DocsPaste => Risk::Approve,
            _ => Risk::Safe,
        };
        // the action only matters for CalendarSave; every other op ignores it
        if op != CalendarSave {
            assert_eq!(op_risk(op, &docs), want, "{op:?}");
            assert_eq!(op_risk(op, &cal_action(&["a@b.co"])), want, "{op:?} must not depend on guests");
        }
    }
    assert_eq!(op_risk(CalendarSave, &cal_action(&[])), Risk::Safe);
    assert_eq!(op_risk(CalendarSave, &cal_action(&["a@b.co"])), Risk::Approve);
    assert_eq!(op_risk(CalendarSave, &cal_action(&["a@b.co", "c@d.co"])), Risk::Approve);
}

// ---------- K2 ----------
#[test]
fn k2_risk_of_docs_approve_calendar_with_guests_approve_everything_else_safe() {
    let want = [Risk::Safe, Risk::Safe, Risk::Safe, Risk::Safe, Risk::Safe, Risk::Safe, Risk::Approve, Risk::Safe];
    for (a, w) in eight_actions().iter().zip(want) {
        assert_eq!(risk_of(a), w, "{a:?}");
    }
    assert_eq!(risk_of(&cal_action(&["a@b.co"])), Risk::Approve);
    // the highest op_risk over ops_of(a): the two always agree
    for a in eight_actions().iter().chain(std::iter::once(&cal_action(&["a@b.co"]))) {
        let top = ops_of(a).iter().map(|op| op_risk(*op, a)).fold(Risk::Safe, |m, r| match (m, r) {
            (Risk::Blocked, _) | (_, Risk::Blocked) => Risk::Blocked,
            (Risk::Approve, _) | (_, Risk::Approve) => Risk::Approve,
            _ => Risk::Safe,
        });
        assert_eq!(risk_of(a), top, "{a:?}");
    }
}

// ---------- K3 ----------
#[test]
fn k3_ops_of_for_all_eight_actions() {
    use OpKind::*;
    let want: [&[OpKind]; 8] = [&[AppOpen], &[AppSwitch], &[MediaKey], &[OpenUrl], &[WebSearch], &[YoutubePlay], &[DocsDraft, DocsOpen, DocsPaste], &[CalendarSave]];
    for (a, w) in eight_actions().iter().zip(want) {
        assert_eq!(ops_of(a), w, "{a:?}");
    }
    assert_eq!(ops_of(&cal_action(&["a@b.co"])), &[CalendarSave]);
}

// ---------- K4 ----------
#[test]
fn k4_a_forged_safe_docs_step_drafts_parks_and_sends_no_docs_open_before_the_approval() {
    let r = Rig::new();
    let forged = Step { action: Action::DocsNew { topic: "WWII".into(), words: Some(300) }, risk: Risk::Safe };
    let rep = r.run(&[forged]);
    assert!(rep.awaiting.is_some(), "parked");
    assert_eq!(r.writer.calls().len(), 1, "the draft is Safe and runs");
    assert!(r.browser.reqs().is_empty(), "no docs_open (nor any other command) before the approval");
    assert!(r.paster.pasted().is_empty());
    let (_, parked) = r.desk.parked().expect("the desk holds it");
    assert_eq!(parked.draft.as_deref(), Some(DRAFT));
    // after the approval it does open the Doc
    r.browser.script(vec![ok(ResultCode::EditorOpen), ok(ResultCode::EditorOpen)]);
    r.approve_and_resume();
    assert_eq!(r.browser.cmds().first(), Some(&Command::DocsOpen));
}

#[test]
fn k4_a_forged_safe_calendar_with_guests_parks_and_sends_no_cal_save() {
    let r = Rig::new();
    let forged = Step { action: cal_action(&["a@b.co"]), risk: Risk::Safe };
    let rep = r.run(&[forged]);
    assert!(rep.awaiting.is_some());
    assert!(r.browser.cmds().is_empty(), "no cal_save before the approval: {:?}", r.browser.cmds());
    assert!(r.desk.parked().is_some());
}

#[test]
fn k4_a_forged_approve_on_a_safe_step_does_not_park_and_a_forged_blocked_does_not_refuse() {
    let r = Rig::new();
    r.browser.script(vec![ok(ResultCode::Playing)]);
    let rep = r.run(&[Step { action: Action::YoutubePlay { query: "a b".into() }, risk: Risk::Approve }]);
    assert!(rep.awaiting.is_none() && r.desk.parked().is_none());
    assert_eq!(r.browser.cmds().len(), 1);
    let r2 = Rig::new();
    let rep = r2.run(&[Step { action: Action::Media { key: MediaArg::Next }, risk: Risk::Blocked }]);
    assert_eq!(r2.media.presses().len(), 1, "Step.risk is never read");
    assert!(rep.awaiting.is_none());
}

// ---------- K5 ----------
#[test]
fn k5_gate_is_the_only_place_a_risk_becomes_run_park_or_refuse() {
    assert_eq!(gate(Risk::Safe), Gate::Run);
    assert_eq!(gate(Risk::Approve), Gate::Park);
    assert_eq!(gate(Risk::Blocked), Gate::Refuse);
}

// ---------- B1 ----------
const PLAN_TERMS: [&str; 25] = [
    "buy", "purchase", "checkout", "pay for", "pay my", "pay the", "make a payment", "payment", "send money", "transfer money", "wire money", "transfer funds", "bank account", "banking",
    "credit card", "debit card", "card number", "cvv", "password", "passcode", "log in", "log me in", "login", "sign in", "sign me in",
];

#[test]
fn b1_the_block_list_is_the_one_in_the_plan() {
    assert_eq!(BLOCK_TERMS, &PLAN_TERMS[..], "FQ6: exactly these terms");
}

#[test]
fn b1_each_term_in_a_sentence_with_case_punctuation_and_please_is_blocked() {
    for term in PLAN_TERMS {
        let sentences = [
            term.to_uppercase(),
            format!("Please {term} now"),
            format!("{term}, please!"),
            format!("Hey, I want to {term} something."),
            format!("{} the thing?", term.replace(' ', "  ")),
            format!("  {term}  "),
        ];
        for s in sentences {
            assert!(blocked_request(&s), "{s:?} must be blocked");
        }
    }
}

// ---------- B2 ----------
#[test]
fn b2_ordinary_commands_are_not_blocked() {
    for s in [
        "Play Payphone",
        "Blinding Lights",
        "pause",
        "Play Banks",
        "blogin",
        "Open 1Password",
        "open chrome",
        "new google doc about the causes of world war two",
        "meeting tomorrow at 3pm called review",
        "play blinding lights on youtube",
        "buyer beware",
        "passwords are hard",
        "",
        "   ",
    ] {
        // whole words only: "buyer", "passwords", "blogin" do not match
        assert!(!blocked_request(s), "{s:?} must not be blocked");
    }
}

// ---------- B5 ----------
#[test]
fn b5_the_known_false_blocks_are_pinned_as_blocked() {
    for s in ["open one password", "play pay the man", "play buy u a drank"] {
        assert!(blocked_request(s), "{s:?}: FQ6 accepts this false block");
    }
}

// ---------- B3 / B4: through the real sink (delivery) ----------
fn blocked_rig(text: &str) -> (super::rules_support::Rig, Arc<FakeRouter>, Arc<PlanBrain>) {
    let log = Arc::new(Log::default());
    let router = FakeRouter::new(Arc::new(Log::default()), Route::PassThrough);
    let brain = PlanBrain::new(reply(vec![info("Plan"), info("x")], 5), vec![yt("a b")]);
    let rig = brain_rig(SinkClock::new(), log, router.clone(), brain.clone(), text);
    (rig, router, brain)
}

#[test]
fn b3_a_blocked_request_shows_the_hand_back_text_and_never_reaches_the_brain() {
    for text in ["buy airpods now", "log in to my bank", "type my password here"] {
        let (rig, _router, brain) = blocked_rig(text);
        rig.ptt();
        rig.wait_line(BLOCKED_TEXT);
        settle();
        assert_eq!(brain.plan_calls.load(Ordering::SeqCst) + brain.think_calls.load(Ordering::SeqCst), 0, "{text:?}: no AI call");
        assert!(!rig.panel.all_line_texts().contains(&"Thinking…".to_string()), "{text:?}: the brain was never asked");
    }
    assert_eq!(BLOCKED_TEXT, "I can't pay, buy, transfer money or log in: please do that yourself");
}

#[test]
fn b4_the_block_list_is_checked_before_the_fast_rules() {
    // "open password" would be a fast rule (open an app called password); the block comes first.
    let (rig, router, brain) = blocked_rig("open password");
    rig.ptt();
    rig.wait_line(BLOCKED_TEXT);
    settle();
    assert!(router.texts().is_empty(), "the fast router was never asked: {:?}", router.texts());
    assert_eq!(brain.plan_calls.load(Ordering::SeqCst), 0);
    // and a normal phrase still goes to the router
    let (rig2, router2, _b) = blocked_rig("open notes");
    rig2.ptt();
    wait("the router saw the phrase", || !router2.texts().is_empty());
    assert!(!rig2.panel.all_line_texts().contains(&BLOCKED_TEXT.to_string()));
}

#[test]
fn b3_a_blocked_request_is_fast_rule_outcome_9_and_logs_no_text() {
    run_isolated(module_path!(), "b3_log_inner");
}
#[test]
#[ignore]
fn b3_log_inner() {
    if !in_child() {
        return;
    }
    install_capture();
    let (rig, _router, _brain) = blocked_rig("buy sentinelwalrus airpods");
    rig.ptt();
    rig.wait_line(BLOCKED_TEXT);
    settle();
    let recs = captured();
    let fast: Vec<&String> = recs.iter().filter(|r| r.contains("fast_rule outcome=9")).collect();
    assert_eq!(fast.len(), 1, "one fast_rule outcome=9 record: {recs:?}");
    for r in &recs {
        assert!(!r.contains("sentinelwalrus") && !r.contains("airpods"), "the spoken text was logged: {r}");
    }
}

// The Ev::Blocked activity row has no injection point in the 7a stubs (the sink takes no `Activity`), so it is
// checked where the desk and the executor take one: the code is 9 and is never reused.
#[test]
fn b3_the_blocked_event_code_is_9() {
    assert_eq!(Ev::Blocked as u8, 9);
    assert_eq!(Ev::Denied as u8, 11);
}
