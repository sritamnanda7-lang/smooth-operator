// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 7a W2 (Rust half, increment 4): the review travels to the panel inside the one eval script, double-encoded
//! like every other payload, with the body cut at 16,000 characters. W1 (the panel page) is Vitest:
//! tests/so/panel/review.test.ts. Plan: draft/step-7a-plan.md (i), (f), W1-W3. `review_view` itself (body ==
//! parked draft, cut at 16,000, hotkey in the footer) is covered by `safety_review_tests`.
use crate::so::panel::{Kind, Line, PanelPayload, ReviewView};
use crate::so::safety::approval::{review_view, Parked};
use crate::so::settings::HotkeyChoice;

use super::exec_support::docs;

fn literal_of(script: &str) -> &str {
    script
        .trim_end_matches(';')
        .strip_prefix("window.soPanel.set(JSON.parse(")
        .and_then(|r| r.strip_suffix("))"))
        .unwrap_or_else(|| panic!("unexpected eval shape: {}", &script[..script.len().min(200)]))
}
/// Layer 1: JS string literal -> JSON text. Layer 2: JSON text -> payload.
fn decode(script: &str) -> PanelPayload {
    let lit = literal_of(script);
    assert!(lit.starts_with('"') && lit.ends_with('"'), "literal must be a quoted string");
    assert!(!lit.contains('\n') && !lit.contains('\r'), "no raw newline in the literal");
    let json_text: String = serde_json::from_str(lit).expect("the literal is a JSON string");
    serde_json::from_str(&json_text).expect("the inner text is payload JSON")
}
fn with_review(body: &str) -> PanelPayload {
    let mut p = PanelPayload::new(vec![Line::new("Waiting for your OK", Kind::Info)]);
    p.review = Some(ReviewView { title: "New Google Doc: t".into(), body: body.to_string(), keys: "Hold Fn and press Enter".into() });
    p
}

#[test]
fn w2_a_review_payload_is_double_encoded_and_decodes_exactly() {
    let nasty = [
        "<img src=x onerror=alert(1)>",
        "say \"hi\" and back\\slash \\\" mix",
        "</script><script>alert(1)</script>",
        "line sep \u{2028} para sep \u{2029} end",
        "first paragraph\n\nsecond\tparagraph\nthird",
        "'single' `tick` ${x} window.soPanel.set(1)",
        "Café 漢字 😀",
    ];
    for body in nasty {
        let p = with_review(body);
        let script = p.eval_script();
        assert!(script.starts_with("window.soPanel.set(JSON.parse(\""), "{script}");
        assert!(!script.contains("</script>") && !script.contains('<'), "no raw `<` in the script: {script}");
        assert!(!script.contains('\u{2028}') && !script.contains('\u{2029}'));
        let back = decode(&script);
        assert_eq!(back, p, "round trip for {body:?}");
        assert_eq!(back.review.as_ref().map(|r| r.body.as_str()), Some(body));
    }
}

#[test]
fn w2_the_review_wire_format_has_title_body_keys_and_is_absent_without_a_review() {
    let v: serde_json::Value = serde_json::to_value(with_review("b")).unwrap();
    assert_eq!(v["review"], serde_json::json!({"title": "New Google Doc: t", "body": "b", "keys": "Hold Fn and press Enter"}));
    let plain: serde_json::Value = serde_json::to_value(PanelPayload::new(vec![Line::new("x", Kind::Info)])).unwrap();
    assert!(plain.get("review").is_none(), "a payload without a review has no review key: {plain}");
    assert_eq!(plain["v"], 1);
}

#[test]
fn w2_the_script_is_still_one_shape_with_a_review() {
    let s = with_review("body").eval_script();
    assert_eq!(s.matches("window.soPanel.set(").count(), 1);
    assert!(s.starts_with("window.soPanel.set(JSON.parse(") && s.ends_with("));"));
}

#[test]
fn w2_a_long_draft_reaches_the_panel_cut_at_16000_characters() {
    let draft = "é".repeat(20_000);
    let parked = Parked { steps: vec![docs("t")], at: 0, draft: Some(draft), cal: None, retries: 0, task: 1 };
    let view = review_view(&parked, HotkeyChoice::Fn);
    let mut p = PanelPayload::new(vec![]);
    p.review = Some(view);
    let back = decode(&p.eval_script());
    assert_eq!(back.review.expect("the review").body, "é".repeat(16_000));
}

#[test]
fn w2_a_body_longer_than_16000_characters_is_cut_again_when_the_script_is_built() {
    // Defence in depth (plan: "body <= 16,000 chars"): a ReviewView built by hand cannot push more through eval.
    let back = decode(&with_review(&"a".repeat(20_000)).eval_script());
    assert_eq!(back.review.expect("the review").body.chars().count(), 16_000);
    let exact = decode(&with_review(&"é".repeat(16_000)).eval_script());
    assert_eq!(exact.review.expect("the review").body, "é".repeat(16_000), "exactly 16,000 characters are kept whole");
}

#[test]
fn w2_the_footer_with_the_current_hotkey_survives_the_trip() {
    let parked = Parked { steps: vec![docs("WWII")], at: 0, draft: Some("text".into()), cal: None, retries: 0, task: 1 };
    for (hk, name) in [(HotkeyChoice::Fn, "Fn"), (HotkeyChoice::RightCmd, "Right Cmd")] {
        let mut p = PanelPayload::new(vec![]);
        p.review = Some(review_view(&parked, hk));
        let back = decode(&p.eval_script());
        let keys = back.review.expect("the review").keys;
        assert!(keys.contains(name) && keys.contains("Enter") && keys.contains("Esc"), "{keys}");
    }
}
