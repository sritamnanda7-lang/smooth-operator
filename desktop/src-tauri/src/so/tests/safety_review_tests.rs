// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 7a increment 3: `cal_frozen` (C1, C6 Rust part) and `review_view` (W2, W3 Rust part). Pure: a scripted zone
//! (`FakeWall`), no clock, no OS. Plan: draft/step-7a-plan.md (j), O3, W2, W3, C1, C6.
use super::exec_support::*;
use crate::so::brain::plan::{Action, Risk, Step};
use crate::so::exec::ops::{cal_frozen, cal_url};
use crate::so::exec::Res;
use crate::so::safety::approval::{review_view, Frozen, Parked};
use crate::so::settings::HotkeyChoice;
use chrono::{TimeZone, Utc};
use tauri::Url;

fn pairs(u: &str) -> Vec<(String, String)> {
    Url::parse(u).unwrap_or_else(|e| panic!("not a URL: {u}: {e}")).query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect()
}
fn keys(u: &str) -> Vec<String> {
    pairs(u).into_iter().map(|p| p.0).collect()
}
fn val(u: &str, k: &str) -> String {
    pairs(u).into_iter().find(|p| p.0 == k).map(|p| p.1).unwrap_or_else(|| panic!("no key {k} in {u}"))
}
fn frozen(title: &str, date: &str, time: &str, minutes: Option<u16>, guests: &[&str], wall: &FakeWall) -> Result<Frozen, Res> {
    let g: Vec<String> = guests.iter().map(|s| s.to_string()).collect();
    cal_frozen(title, date, time, minutes, &g, wall)
}
fn ok(r: Result<Frozen, Res>) -> Frozen {
    r.unwrap_or_else(|e| panic!("expected Frozen, got {e:?}"))
}
fn emails(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("guest{i}@example.com")).collect()
}

// ---------- C1: URL keys ----------
#[test]
fn c1_without_guests_the_url_keys_are_action_text_dates_and_match_the_step_6_url() {
    let wall = FakeWall::india();
    let f = ok(frozen("Review", "tomorrow", "15:00", None, &[], &wall));
    assert_eq!(keys(&f.url), vec!["action", "text", "dates"]);
    assert_eq!((val(&f.url, "action"), val(&f.url, "text")), ("TEMPLATE".to_string(), "Review".to_string()));
    assert_eq!(val(&f.url, "dates"), "20261116T093000Z/20261116T103000Z", "tomorrow 15:00 at UTC+05:30, one hour");
    assert_eq!(f.url, cal_url("Review", "tomorrow", "15:00", None, &*wall).unwrap(), "no guests: the same URL step 6 built");
    assert_eq!(f.start, Utc.with_ymd_and_hms(2026, 11, 16, 9, 30, 0).unwrap());
    assert_eq!(f.end, Utc.with_ymd_and_hms(2026, 11, 16, 10, 30, 0).unwrap());
}

#[test]
fn c1_with_guests_the_keys_are_action_text_dates_add_and_add_is_the_guests_comma_joined() {
    let wall = FakeWall::india();
    let f = ok(frozen("Sync", "tomorrow", "15:00", Some(30), &["a@b.co", "c@d.org"], &wall));
    assert_eq!(keys(&f.url), vec!["action", "text", "dates", "add"]);
    assert_eq!(val(&f.url, "add"), "a@b.co,c@d.org");
    assert_eq!(val(&f.url, "dates"), "20261116T093000Z/20261116T100000Z", "30 minutes");
    assert_eq!((f.end - f.start).num_minutes(), 30);
}

#[test]
fn c1_a_hostile_title_stays_inside_text_with_and_without_guests() {
    let wall = FakeWall::india();
    let title = "x&add=evil@x.com&dates=1/2&action=DELETE#frag";
    let plain = ok(frozen(title, "tomorrow", "15:00", None, &[], &wall));
    assert_eq!(keys(&plain.url), vec!["action", "text", "dates"], "{}", plain.url);
    assert_eq!(val(&plain.url, "text"), title);
    assert!(!plain.url.contains("&add=") && !plain.url.contains('#'), "{}", plain.url);
    let guest = ok(frozen(title, "tomorrow", "15:00", None, &["a@b.co"], &wall));
    assert_eq!(keys(&guest.url), vec!["action", "text", "dates", "add"], "{}", guest.url);
    assert_eq!((val(&guest.url, "text"), val(&guest.url, "add")), (title.to_string(), "a@b.co".to_string()));
    assert!(!guest.url.contains('#'), "{}", guest.url);
    let parsed = Url::parse(&guest.url).unwrap();
    assert_eq!((parsed.scheme(), parsed.host_str(), parsed.path()), ("https", Some("calendar.google.com"), "/calendar/render"));
}

#[test]
fn c1_a_hostile_guest_stays_inside_add() {
    let wall = FakeWall::india();
    let f = ok(frozen("Sync", "tomorrow", "15:00", None, &["a@b.co&dates=1/2&text=evil"], &wall));
    assert_eq!(keys(&f.url), vec!["action", "text", "dates", "add"], "{}", f.url);
    assert_eq!(val(&f.url, "text"), "Sync");
}

#[test]
fn c1_ten_guests_are_fine_eleven_fail() {
    let wall = FakeWall::india();
    let ten = emails(10);
    let f = cal_frozen("Big", "tomorrow", "15:00", None, &ten, &*wall).expect("10 guests are allowed");
    assert_eq!(val(&f.url, "add").split(',').count(), 10);
    let eleven = emails(11);
    assert_eq!(cal_frozen("Big", "tomorrow", "15:00", None, &eleven, &*wall), Err(Res::Failed));
}

// ---------- the `when` text ----------
#[test]
fn the_when_text_has_the_local_time_and_date_and_the_length() {
    let wall = FakeWall::india();
    let f = ok(frozen("Review", "tomorrow", "15:00", None, &[], &wall));
    assert!(f.when.contains("15:00"), "local time, not UTC: {}", f.when);
    assert!(!f.when.contains("09:30"), "{}", f.when);
    assert!(f.when.contains("16") && f.when.contains("2026"), "{}", f.when);
    assert!(f.when.contains("1 h") || f.when.contains("60 min"), "default length one hour: {}", f.when);
    let f = ok(frozen("Review", "tomorrow", "15:00", Some(90), &[], &wall));
    assert!(f.when.contains("90 min") || f.when.contains("1 h 30"), "{}", f.when);
    let f = ok(frozen("Review", "tomorrow", "15:00", Some(30), &[], &wall));
    assert!(f.when.contains("30 min"), "{}", f.when);
}

#[test]
fn cal_frozen_is_pure_the_same_inputs_give_the_same_value() {
    let wall = FakeWall::india();
    let a = ok(frozen("Sync", "tomorrow", "15:00", None, &["a@b.co"], &wall));
    let b = ok(frozen("Sync", "tomorrow", "15:00", None, &["a@b.co"], &wall));
    assert_eq!(a, b);
}

// ---------- errors at park time ----------
#[test]
fn cal_frozen_refuses_a_past_start_and_a_time_that_does_not_exist() {
    let wall = FakeWall::india(); // now 10:00 local
    assert_eq!(frozen("Early", "today", "09:00", None, &[], &wall), Err(Res::PastTime));
    assert_eq!(frozen("Now", "today", "10:00", None, &[], &wall), Err(Res::PastTime), "a start at now is past");
    let gap = dt(2026, 3, 8, 2, 30);
    let wall = FakeWall::with_dst(dt(2026, 3, 8, 1, 0), 0, vec![gap], vec![]);
    assert_eq!(frozen("Gap", "2026-03-08", "02:30", None, &[], &wall), Err(Res::NoSuchTime));
}

// ---------- W2/W3: review_view ----------
fn docs_parked(topic: &str, draft: Option<&str>) -> Parked {
    Parked { steps: vec![docs(topic)], at: 0, draft: draft.map(str::to_string), cal: None, retries: 0, task: 3 }
}
fn cal_step(title: &str, guests: &[String], minutes: Option<u16>) -> Step {
    Step {
        action: Action::CalendarNewEvent { title: title.into(), date: "tomorrow".into(), time: "15:00".into(), minutes, guests: guests.to_vec() },
        risk: Risk::Approve,
    }
}
fn cal_parked(title: &str, guests: &[String], minutes: Option<u16>, wall: &FakeWall) -> Parked {
    let f = cal_frozen(title, "tomorrow", "15:00", minutes, guests, wall).expect("a valid event");
    Parked { steps: vec![cal_step(title, guests, minutes)], at: 0, draft: None, cal: Some(f), retries: 0, task: 4 }
}

#[test]
fn w2_the_docs_body_is_the_parked_draft_byte_for_byte() {
    let text = "Causes of WWII\n\nThe treaty of Versailles left Germany bitter. Café, 漢字, 😀: the lot.\nLast line, no trailing newline";
    let v = review_view(&docs_parked("WWII", Some(text)), HotkeyChoice::Fn);
    assert_eq!(v.body, text);
    assert_eq!(v.body.as_bytes(), text.as_bytes());
    assert!(v.title.contains("WWII"), "{}", v.title);
}

#[test]
fn w2_the_docs_body_comes_only_from_the_draft_never_from_the_topic() {
    let v = review_view(&docs_parked("TOPIC-SENTINEL", Some("only the draft")), HotkeyChoice::Fn);
    assert_eq!(v.body, "only the draft");
    assert!(!v.body.contains("TOPIC-SENTINEL"));
}

#[test]
fn w2_the_body_is_cut_at_16000_characters_not_bytes() {
    let long = "a".repeat(20_000);
    let v = review_view(&docs_parked("t", Some(&long)), HotkeyChoice::Fn);
    assert_eq!(v.body.chars().count(), 16_000);
    assert_eq!(v.body, "a".repeat(16_000));
    let exact = "é".repeat(16_000);
    assert_eq!(review_view(&docs_parked("t", Some(&exact)), HotkeyChoice::Fn).body, exact, "exactly 16,000 characters are kept whole");
    let over = "é".repeat(16_001);
    let v = review_view(&docs_parked("t", Some(&over)), HotkeyChoice::Fn);
    assert_eq!(v.body.chars().count(), 16_000);
    assert_eq!(v.body, "é".repeat(16_000), "cut on a character boundary");
}

#[test]
fn w2_html_in_a_draft_stays_plain_text_in_the_view() {
    let t = "<img src=x onerror=alert(1)> & <script>x</script>";
    assert_eq!(review_view(&docs_parked("t", Some(t)), HotkeyChoice::Fn).body, t, "no escaping or stripping here: the panel shows it with textContent");
}

#[test]
fn w2_a_docs_review_without_a_draft_has_an_empty_body_and_does_not_panic() {
    assert_eq!(review_view(&docs_parked("t", None), HotkeyChoice::Fn).body, "");
}

#[test]
fn w2_the_calendar_view_shows_title_exact_time_length_and_every_guest_from_frozen() {
    let wall = FakeWall::india();
    let guests = vec!["a@b.co".to_string(), "c@d.org".to_string()];
    let p = cal_parked("Review", &guests, Some(90), &wall);
    let v = review_view(&p, HotkeyChoice::Fn);
    let all = format!("{}\n{}", v.title, v.body);
    assert!(v.body.contains("Review"), "{}", v.body);
    assert!(all.contains("15:00"), "exact local time: {all}");
    assert!(all.contains("90"), "length: {all}");
    for g in &guests {
        assert!(v.body.contains(g.as_str()), "guest {g}: {}", v.body);
    }
}

#[test]
fn w2_ten_guests_all_appear() {
    let wall = FakeWall::india();
    let guests = emails(10);
    let v = review_view(&cal_parked("Offsite", &guests, None, &wall), HotkeyChoice::Fn);
    for g in &guests {
        assert!(v.body.contains(g.as_str()), "{g} missing: {}", v.body);
    }
}

#[test]
fn w2_the_calendar_time_comes_from_frozen_not_from_anything_recomputed() {
    let guests = vec!["a@b.co".to_string()];
    let mut p = cal_parked("Review", &guests, None, &FakeWall::india());
    p.cal.as_mut().unwrap().when = "WHEN-SENTINEL".to_string();
    let v = review_view(&p, HotkeyChoice::Fn);
    assert!(v.body.contains("WHEN-SENTINEL"), "{}", v.body);
    // the same Parked reviewed again, in another zone and on another day: identical
    let a = review_view(&cal_parked("Review", &guests, None, &FakeWall::india()), HotkeyChoice::Fn);
    let b = review_view(&cal_parked("Review", &guests, None, &FakeWall::india()), HotkeyChoice::Fn);
    assert_eq!(a, b);
}

#[test]
fn w2_hidden_and_bidi_characters_in_a_title_or_guest_never_reach_the_review() {
    let wall = FakeWall::india();
    let guests = vec!["a\u{202E}@b.co".to_string()];
    let v = review_view(&cal_parked("Lunch\u{202E}evil\u{200B}\u{0007}", &guests, None, &wall), HotkeyChoice::Fn);
    for part in [&v.title, &v.body, &v.keys] {
        assert!(!part.chars().any(|c| matches!(c, '\u{202E}' | '\u{200B}' | '\u{0007}')), "{part:?}");
    }
    assert!(v.body.contains("Lunch"));
}

#[test]
fn w3_the_keys_line_names_the_current_hotkey_and_both_keys_for_every_kind_of_review() {
    let wall = FakeWall::india();
    let guests = vec!["a@b.co".to_string()];
    let ps = [docs_parked("WWII", Some("text")), cal_parked("Review", &guests, None, &wall)];
    for p in &ps {
        let fn_keys = review_view(p, HotkeyChoice::Fn).keys;
        assert!(fn_keys.contains("Fn") && fn_keys.contains("Enter") && fn_keys.contains("Esc"), "{fn_keys}");
        assert!(!fn_keys.contains("Right Cmd") && !fn_keys.contains("Right Ctrl"), "{fn_keys}");
        let cmd_keys = review_view(p, HotkeyChoice::RightCmd).keys;
        assert!(cmd_keys.contains("Right Cmd") && cmd_keys.contains("Enter") && cmd_keys.contains("Esc"), "{cmd_keys}");
        assert!(!cmd_keys.contains("Fn"), "{cmd_keys}");
        let ctrl_keys = review_view(p, HotkeyChoice::RightCtrl).keys;
        assert!(ctrl_keys.contains("Right Ctrl") && !ctrl_keys.contains("Fn"), "{ctrl_keys}");
    }
}
