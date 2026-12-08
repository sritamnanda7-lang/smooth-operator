// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 4 debug fake provider tests FK1-FK5 (debug builds only, like the module). The plan lists the fake's
//! phrases but no unit tests; the fake feeds Claude's manual runs M1-M7, so its replies are pinned here.
//! Every reply goes through the REAL parser. Fakes only: no network, no key.
use super::brain_support::*;
use crate::so::brain::fake::{FakeProvider, ENV_FLAG};
use crate::so::brain::plan::{parse, BrainOutput, Reject};
use crate::so::brain::prompt::request;
use crate::so::brain::provider::{Provider, ProviderError, ProviderId};

fn ask(phrase: &str) -> Result<String, ProviderError> {
    FakeProvider::new().ask(&request(phrase), "fake-model", &key(KEY_SENTINEL))
}

#[test]
fn fk1_the_flag_name_is_so_brain_fake() {
    assert_eq!(ENV_FLAG, "SO_BRAIN_FAKE");
    let id = FakeProvider::new().id();
    assert!(id == ProviderId::Claude || id == ProviderId::Gemini);
}

#[test]
fn fk2_the_default_reply_is_a_valid_two_step_plan_through_the_real_parser() {
    for phrase in ["play blinding lights on youtube", "open youtube", "anything else here"] {
        let raw = ask(phrase).expect("a reply");
        match parse(&raw) {
            Ok(BrainOutput::Plan(steps)) => assert_eq!(steps.len(), 2, "{phrase}"),
            other => panic!("{phrase}: {other:?}"),
        }
    }
}

#[test]
fn fk3_phrases_drive_a_question_garbage_and_a_risk_field() {
    let q = ask("fake question about hello").expect("a reply");
    assert!(matches!(parse(&q), Ok(BrainOutput::Question(_))), "{q}");
    let g = ask("fake garbage x").expect("a reply");
    assert_eq!(parse(&g), Err(Reject::NotJson), "{g}");
    let r = ask("fake risk x").expect("a reply");
    assert!(r.contains("\"risk\""), "the risk reply must carry a risk field: {r}");
    assert!(parse(&r).is_err(), "and the real parser must reject it: {r}");
}

#[test]
fn fk4_phrases_drive_each_error() {
    assert_eq!(ask("fake 401 x"), Err(ProviderError::KeyInvalid));
    assert_eq!(ask("fake 429 x"), Err(ProviderError::RateLimited { retry_after_s: None }));
    assert_eq!(ask("fake 500 x"), Err(ProviderError::Server(500)));
    assert_eq!(ask("fake offline x"), Err(ProviderError::Offline));
    assert_eq!(ask("fake spend x"), Err(ProviderError::SpendLimit));
}

#[test]
fn fk5_the_fake_reads_the_phrase_from_the_wrapped_transcript_only() {
    // A phrase that merely contains the word "fake" later on, or in other case, is a normal command.
    let raw = ask("make a fake plan please").expect("a reply");
    assert!(matches!(parse(&raw), Ok(BrainOutput::Plan(_))), "{raw}");
    assert!(FakeProvider::new().check_key(&key(KEY_SENTINEL)).is_ok());
}

// ---------- step 7a fix round 3 (SF5): the debug fake Docs writer ----------
// Expected public item (builder adds it in brain/fake.rs, debug builds only): `FakeWriter` with `new()` (no
// arguments: no provider, no key, no network), implementing `brain::draft::Writer`. `stt/mod.rs` uses it as
// the writer when `SO_BRAIN_FAKE=1`.
use crate::so::brain::draft::{clean_draft, Writer};
use crate::so::brain::fake::FakeWriter;

#[test]
fn fw1_the_fake_writer_gives_a_fixed_multi_line_draft_with_an_img_onerror_line_and_an_emoji() {
    let w = FakeWriter::new();
    let a = w.draft("Causes of WWII", 300).expect("a draft with no key and no network");
    assert!(a.lines().count() >= 3, "multi-line: {a:?}");
    assert!(a.lines().any(|l| l.trim() == "<img src=x onerror=alert(1)>"), "an <img onerror> line of its own: {a:?}");
    assert!(a.chars().any(|c| (c as u32) > 0xFFFF), "an emoji outside the BMP (checks the review's surrogate handling): {a:?}");
    // fixed text: the same for any topic and word count
    assert_eq!(w.draft("something else", 50), Ok(a.clone()));
    assert_eq!(FakeWriter::new().draft("Causes of WWII", 300), Ok(a));
}

#[test]
fn fw2_the_fake_draft_is_already_clean_so_the_review_and_the_paste_see_the_same_text() {
    let a = FakeWriter::new().draft("t", 300).expect("a draft");
    assert_eq!(clean_draft(&a), Ok(a));
}

#[test]
fn fw3_the_fake_writer_is_a_writer_object_and_never_fails_on_odd_input() {
    let w: std::sync::Arc<dyn Writer> = std::sync::Arc::new(FakeWriter::new());
    for (topic, words) in [("", 0u16), ("x", 1), ("a <topic> & more", 2_000), ("\u{1F600}", u16::MAX)] {
        assert!(w.draft(topic, words).is_ok(), "{topic:?} {words}");
    }
}
