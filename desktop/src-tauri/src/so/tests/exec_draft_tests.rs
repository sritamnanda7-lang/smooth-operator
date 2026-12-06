// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 7a increment 4, executor side of the Docs draft: O3 (the review shows exactly what is pasted: the executor
//! calls `clean_draft` before it parks, review-increment-3 S6) and O8 (draft text never reaches a log or the
//! activity log). O4-O7 and O9 are already covered by `exec_approval_tests`, `exec_inc3_tests` and `exec_tests`
//! (checked first, not repeated). Fakes only; plan: draft/step-7a-plan.md (i) Docs.
use super::exec_support::*;
use super::rules_support::{captured, in_child, install_capture, run_isolated};
use crate::so::brain::draft::DraftError;
use crate::so::exec::Res;
use crate::so::safety::approval::review_view;
use crate::so::settings::HotkeyChoice;

/// A draft with every kind of trouble: bidi override, zero-width, bell, CRLF.
const DIRTY: &str = "Intro\u{202E}evil\u{200B} text\r\nSecond\u{0007} line\r\n\r\nThird\u{FEFF}";
const CLEAN: &str = "Introevil text\nSecond line\n\nThird";

#[test]
fn o3_the_executor_cleans_the_draft_before_it_parks() {
    let r = Rig::new();
    r.writer.script(vec![Ok(DIRTY.to_string())]);
    let rep = r.run(&[docs("WWII")]);
    assert!(rep.awaiting.is_some(), "the draft parks");
    let (_, p) = r.desk.parked().expect("parked");
    assert_eq!(p.draft.as_deref(), Some(CLEAN), "Parked.draft == clean_draft(raw), not the raw text");
}

#[test]
fn o3_the_review_body_is_byte_for_byte_the_parked_draft_and_that_is_what_is_pasted() {
    let r = Rig::new();
    r.writer.script(vec![Ok(DIRTY.to_string())]);
    r.run(&[docs("WWII")]);
    let (_, parked) = r.desk.parked().expect("parked");
    let draft = parked.draft.clone().expect("a draft");
    let view = review_view(&parked, HotkeyChoice::Fn);
    assert_eq!(view.body.as_bytes(), draft.as_bytes(), "review == parked draft, byte for byte (hidden characters would have become spaces)");
    r.browser.script(vec![ok(crate::so::link::protocol::ResultCode::EditorOpen), ok(crate::so::link::protocol::ResultCode::EditorOpen)]);
    r.approve_and_resume();
    assert_eq!(r.paster.pasted(), vec![draft], "pasted == reviewed == cleaned");
    assert_eq!(r.paster.pasted(), vec![CLEAN.to_string()]);
}

#[test]
fn o3_a_clean_draft_is_parked_and_pasted_unchanged() {
    let r = Rig::new();
    r.run(&[docs("t")]);
    assert_eq!(r.desk.parked().and_then(|p| p.1.draft), Some(DRAFT.to_string()), "newlines and punctuation survive");
}

#[test]
fn o3_a_draft_that_is_only_hidden_characters_is_a_bad_reply_and_nothing_parks() {
    let r = Rig::new();
    r.writer.script(vec![Ok("\u{200B}\u{202E}\u{0007}".to_string())]);
    let rep = r.run(&[docs("t")]);
    assert_eq!(rep.steps.last().map(|s| s.res), Some(Res::Draft(DraftError::BadReply)), "nothing is left after cleaning");
    assert!(rep.awaiting.is_none() && r.desk.parked().is_none() && r.paster.pasted().is_empty());
}

#[test]
fn o3_the_length_limit_counts_the_cleaned_text() {
    // 16,000 visible characters plus hidden ones: after cleaning it is exactly 16,000 and parks whole
    let r = Rig::new();
    let raw = format!("{}\u{200B}\u{202E}", "x".repeat(16_000));
    r.writer.script(vec![Ok(raw)]);
    let rep = r.run(&[docs("t")]);
    assert!(rep.awaiting.is_some(), "{:?}", rep.steps.last().map(|s| s.res));
    assert_eq!(r.desk.parked().and_then(|p| p.1.draft), Some("x".repeat(16_000)));
}

// ---------- O8: draft text never in a log or the activity log ----------
const DRAFT_WORDS: &str = "pumpernickel-draft-walrus";
const TOPIC_WORDS: &str = "marmalade-topic-heron";

#[test]
fn o8_draft_and_topic_text_never_reach_the_logs_or_the_activity_log() {
    run_isolated(module_path!(), "o8_inner");
}
#[test]
#[ignore]
fn o8_inner() {
    if !in_child() {
        return;
    }
    install_capture();
    let baseline = captured().len();
    let r = Rig::new();
    r.writer.script(vec![Ok(format!("{DRAFT_WORDS} first.\n{DRAFT_WORDS} second."))]);
    r.run(&[docs(TOPIC_WORDS)]);
    r.browser.script(vec![ok(crate::so::link::protocol::ResultCode::EditorOpen), ok(crate::so::link::protocol::ResultCode::EditorOpen)]);
    r.approve_and_resume();
    // a failed draft and a skipped one too
    let r2 = Rig::new();
    r2.writer.script(vec![Err(DraftError::BadReply)]);
    r2.run(&[docs(TOPIC_WORDS)]);
    let r3 = Rig::new();
    r3.writer.script(vec![Ok(format!("{DRAFT_WORDS} third."))]);
    r3.run(&[docs(TOPIC_WORDS)]);
    r3.press(crate::so::safety::approval::ChordKey::Esc, 700);
    let logs: Vec<String> = captured().into_iter().skip(baseline).collect();
    for l in &logs {
        let low = l.to_lowercase();
        assert!(!low.contains(DRAFT_WORDS) && !low.contains(TOPIC_WORDS) && !low.contains("draft-sentinel"), "text in a log line: {l}");
    }
    // the activity rows are integers by type; the codes stay inside the plan's tables
    for rig in [&r, &r2, &r3] {
        for (_, _, act, op, res) in rig.act.rows() {
            assert!(act < 100 && op < 100 && res < 100, "{act} {op} {res}");
        }
    }
}
