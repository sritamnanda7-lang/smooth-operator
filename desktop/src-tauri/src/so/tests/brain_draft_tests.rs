// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 7a increment 4 (Rust side), the AI text writer: O1 (what a `ReplyFormat::Text` request looks like at the
//! provider: no schema, no tools, the token cap and the total time from the format) and O2 (`clean_draft`).
//! Plan: draft/step-7a-plan.md (i) Docs, O1, O2. A local 127.0.0.1 server stands in for the AI host.
//!
//! Not testable yet (reported, no public seam in the stubs): the writer type that turns `(topic, words)` into a
//! `BrainRequest` (default 300 words, max 2,000, `max_tokens = min(words*2+200, 4500)`, total 35 s, the shared
//! in-flight / 120-per-hour limits with the plan brain, one `TimedKeys` shared by Brain and Writer, a 5xx retry
//! only if time is left). The plan names no type for it; those rows follow once a builder stub exists.
use super::brain_support::*;
use crate::so::brain::claude::ClaudeProvider;
use crate::so::brain::draft::{clean_draft, DraftError, DEFAULT_WORDS, MAX_DRAFT_CHARS};
use crate::so::brain::gemini::GeminiProvider;
use crate::so::brain::provider::{BrainRequest, Provider, ProviderError, ReplyFormat};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

const ESSAY: &str = "The causes of WWII.\nFirst paragraph, plain text, not JSON: {not json}.";
fn text_request(max_tokens: u32, total: Duration) -> BrainRequest {
    BrainRequest { system: "WRITER-SYSTEM", user: "<topic>causes of WWII</topic>".to_string(), format: ReplyFormat::Text { max_tokens, total } }
}
fn gem_ok(text: &str) -> String {
    json!({"candidates": [{"content": {"role": "model", "parts": [{"text": text}]}, "finishReason": "STOP"}]}).to_string()
}
fn claude_ok(text: &str) -> String {
    json!({"id": "msg_1", "type": "message", "role": "assistant", "content": [{"type": "text", "text": text}], "stop_reason": "end_turn"}).to_string()
}
const GEM_MODEL: &str = "gemini-3.5-flash-lite";
const CLAUDE_MODEL: &str = "claude-haiku-5-5";

/// Every key (at any depth) of a JSON value, so a schema or tool block cannot hide in a nested object.
fn all_keys(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                out.push(k.clone());
                all_keys(x, out);
            }
        }
        Value::Array(a) => a.iter().for_each(|x| all_keys(x, out)),
        _ => {}
    }
}
const SCHEMA_OR_TOOLS: [&str; 9] = ["output_config", "responseJsonSchema", "responseSchema", "json_schema", "tools", "tool_choice", "toolConfig", "functionDeclarations", "schema"];

// ---------- O1: the Text request ----------
#[test]
fn o1_claude_text_request_has_no_schema_and_no_tools_and_the_token_cap_from_the_format() {
    for model in [CLAUDE_MODEL, "claude-sonnet-5-5"] {
        let srv = TestServer::json(200, &claude_ok(ESSAY));
        let out = ClaudeProvider::with_base(&srv.base()).ask(&text_request(800, Duration::from_secs(35)), model, &key(KEY_SENTINEL));
        assert_eq!(out, Ok(ESSAY.to_string()), "the text comes back as it is (it is not a plan, not JSON)");
        let reqs = srv.requests();
        assert_eq!(reqs.len(), 1);
        let b = reqs[0].json();
        let mut keys = vec![];
        all_keys(&b, &mut keys);
        for bad in SCHEMA_OR_TOOLS {
            assert!(!keys.iter().any(|k| k == bad), "{model}: the Text request body has `{bad}`: {}", reqs[0].body_text());
        }
        assert_eq!(b["max_tokens"], 800, "{model}: max_tokens comes from ReplyFormat::Text, not the plan's 1024");
        assert_eq!(b["system"], "WRITER-SYSTEM");
        assert_eq!(b["messages"], json!([{"role": "user", "content": "<topic>causes of WWII</topic>"}]));
        assert_eq!(b["model"], model);
        let others = format!("{}\n{}", reqs[0].target, reqs[0].body_text());
        assert!(!others.contains(KEY_SENTINEL), "the key is only ever a header");
    }
}

#[test]
fn o1_gemini_text_request_has_no_schema_no_tools_no_json_mime_and_the_token_cap_from_the_format() {
    let srv = TestServer::json(200, &gem_ok(ESSAY));
    let out = GeminiProvider::with_base(&srv.base()).ask(&text_request(4500, Duration::from_secs(35)), GEM_MODEL, &key(KEY_SENTINEL));
    assert_eq!(out, Ok(ESSAY.to_string()), "the text comes back as it is");
    let reqs = srv.requests();
    assert_eq!(reqs.len(), 1);
    let b = reqs[0].json();
    let mut keys = vec![];
    all_keys(&b, &mut keys);
    for bad in SCHEMA_OR_TOOLS {
        assert!(!keys.iter().any(|k| k == bad), "the Text request body has `{bad}`: {}", reqs[0].body_text());
    }
    assert_ne!(b["generationConfig"]["responseMimeType"], "application/json", "plain text, not JSON");
    assert_eq!(b["generationConfig"]["maxOutputTokens"], 4500, "from ReplyFormat::Text, not the plan's 2048");
    assert_eq!(b["systemInstruction"]["parts"][0]["text"], "WRITER-SYSTEM");
    assert_eq!(b["contents"], json!([{"role": "user", "parts": [{"text": "<topic>causes of WWII</topic>"}]}]));
    let others = format!("{}\n{}", reqs[0].target, reqs[0].body_text());
    assert!(!others.contains(KEY_SENTINEL), "the key is only ever a header");
    assert_eq!(reqs[0].header("x-goog-api-key"), Some(KEY_SENTINEL));
}

#[test]
fn o1_the_plan_request_is_unchanged_by_the_text_format() {
    // regression guard: `Plan` still carries the schema and the plan caps (step 4 H1/H2)
    let plan = BrainRequest { system: "SYS", user: "u".into(), format: ReplyFormat::Plan };
    let c = TestServer::json(200, &claude_ok("{}"));
    let _ = ClaudeProvider::with_base(&c.base()).ask(&plan, CLAUDE_MODEL, &key(KEY_SENTINEL));
    let b = c.requests()[0].json();
    assert_eq!(b["max_tokens"], 1024);
    assert_eq!(b["output_config"]["format"]["type"], "json_schema");
    let g = TestServer::json(200, &gem_ok("{}"));
    let _ = GeminiProvider::with_base(&g.base()).ask(&plan, GEM_MODEL, &key(KEY_SENTINEL));
    let b = g.requests()[0].json();
    assert_eq!(b["generationConfig"]["maxOutputTokens"], 2048);
    assert_eq!(b["generationConfig"]["responseMimeType"], "application/json");
}

#[test]
fn o1_the_total_time_of_a_text_request_is_the_one_in_the_format_not_the_20_s_plan_limit() {
    // The server answers after 2.5 s; a `total` of 400 ms must give up long before that (and before 20 s).
    for claude in [true, false] {
        let body = if claude { claude_ok(ESSAY) } else { gem_ok(ESSAY) };
        let srv = TestServer::start(Arc::new(move |_req, s| {
            std::thread::sleep(Duration::from_millis(2500));
            respond(s, 200, &[("content-type", "application/json")], body.as_bytes());
        }));
        let req = text_request(500, Duration::from_millis(400));
        let t = Instant::now();
        let out = if claude {
            ClaudeProvider::with_base(&srv.base()).ask(&req, CLAUDE_MODEL, &key(KEY_SENTINEL))
        } else {
            GeminiProvider::with_base(&srv.base()).ask(&req, GEM_MODEL, &key(KEY_SENTINEL))
        };
        assert_eq!(out, Err(ProviderError::Timeout), "claude={claude}");
        assert!(t.elapsed() < Duration::from_millis(2000), "claude={claude}: gave up after {:?}", t.elapsed());
    }
}

#[test]
fn o1_a_longer_total_lets_a_slow_text_answer_through() {
    // the other half: `total` is the limit, not a fixed short one (a 35 s writer must not be cut at 20 s or less)
    let srv = TestServer::start(Arc::new(|_req, s| {
        std::thread::sleep(Duration::from_millis(600));
        respond(s, 200, &[("content-type", "application/json")], claude_ok(ESSAY).as_bytes());
    }));
    let out = ClaudeProvider::with_base(&srv.base()).ask(&text_request(500, Duration::from_secs(5)), CLAUDE_MODEL, &key(KEY_SENTINEL));
    assert_eq!(out, Ok(ESSAY.to_string()));
}

#[test]
fn o1_the_draft_constants_follow_the_plan() {
    assert_eq!(DEFAULT_WORDS, 300);
    assert_eq!(MAX_DRAFT_CHARS, 16_000);
}

// ---------- O2: clean_draft ----------
#[test]
fn o2_plain_text_with_newlines_and_unicode_passes_through_byte_for_byte() {
    let t = "Causes of WWII\n\nThe treaty of Versailles left Germany bitter. Café, 漢字, 😀: the lot.\nLast line";
    assert_eq!(clean_draft(t), Ok(t.to_string()));
    assert_eq!(clean_draft("x"), Ok("x".to_string()));
}

#[test]
fn o2_bidi_zero_width_and_other_hidden_characters_are_removed() {
    let hidden = ['\u{202E}', '\u{202A}', '\u{2066}', '\u{2069}', '\u{200B}', '\u{200D}', '\u{FEFF}', '\u{2060}', '\u{AD}', '\u{2028}', '\u{2029}', '\u{0007}', '\u{0000}', '\u{001B}', '\u{200F}'];
    for c in hidden {
        let raw = format!("be{c}fore{c} after");
        assert_eq!(clean_draft(&raw), Ok("before after".to_string()), "U+{:04X} must be removed, not turned into a space", c as u32);
    }
    let all: String = hidden.iter().map(|c| format!("a{c}")).collect();
    assert_eq!(clean_draft(&all), Ok("a".repeat(hidden.len())));
}

#[test]
fn o2_newline_is_kept_and_crlf_becomes_newline() {
    assert_eq!(clean_draft("one\r\ntwo\r\n\r\nthree"), Ok("one\ntwo\n\nthree".to_string()));
    assert_eq!(clean_draft("a\nb\n"), Ok("a\nb\n".to_string()));
    let out = clean_draft("x\r\ny\rz").expect("ok");
    assert!(!out.contains('\r'), "no carriage return survives: {out:?}");
    assert!(out.starts_with("x\ny"), "{out:?}");
}

#[test]
fn o2_empty_and_nothing_left_after_cleaning_is_a_bad_reply() {
    assert_eq!(clean_draft(""), Err(DraftError::BadReply));
    assert_eq!(clean_draft("\u{200B}\u{202E}\u{0007}"), Err(DraftError::BadReply), "only hidden characters: nothing is left");
}

#[test]
fn o2_16000_characters_are_fine_16001_are_a_bad_reply_counted_in_characters() {
    assert_eq!(clean_draft(&"x".repeat(16_000)).map(|s| s.chars().count()), Ok(16_000));
    assert_eq!(clean_draft(&"x".repeat(16_001)), Err(DraftError::BadReply));
    assert_eq!(clean_draft(&"é".repeat(16_000)), Ok("é".repeat(16_000)), "characters, not bytes (32,000 bytes)");
    assert_eq!(clean_draft(&"é".repeat(16_001)), Err(DraftError::BadReply));
    assert_eq!(clean_draft(&"😀".repeat(16_000)).map(|s| s.chars().count()), Ok(16_000));
}

#[test]
fn o2_the_result_is_idempotent_so_review_and_paste_see_the_same_bytes() {
    let raw = "A\u{202E}B\r\nC\u{200B}D\n\u{FEFF}E";
    let once = clean_draft(raw).expect("ok");
    assert_eq!(once, "AB\nCD\nE");
    assert_eq!(clean_draft(&once), Ok(once.clone()));
}
