// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 7a H1-H12: chords (hotkey+Enter / hotkey+Esc), Esc x 2, the swallow set, the direct `Controls` path.
//! Detector + session through the pure `Engine` (injected time), the real handy-keys matcher with the spike Y4
//! flag data, and the real `SpeechSink` / watcher with fakes. Plan: draft/step-7a-plan.md (g), (h).
//!
//! Y4 data (draft/step-7a-plan.md Decisions log, 2026-11-23, MacBook built-in keyboard, handy-keys 0.3.4):
//! Fn+Return arrives as KeypadEnter flags=FN; Fn+Esc = Escape FN; Right Cmd+Return = Return CMD_RIGHT;
//! Right Cmd+Esc = Escape CMD_RIGHT; plain Return/Esc flags=0; plain Up/Down carry the OS FN flag;
//! Fn+Up/Down still report UpArrow/DownArrow with FN (not PageUp/PageDown).
use super::exec_support::FakeControls;
use super::rules_support::{captured, in_child, install_capture, run_isolated, wait, wait_until, FakeClock, FakePanel, FakeRec, FakeStopper, FakeTap, FakeTr, Log, SAMPLES};
use crate::so::hotkey::detector::{DetOut, Detector};
use crate::so::hotkey::session::Mode::{FreeTalk, PushToTalk};
use crate::so::hotkey::session::TalkEvent::{self, Armed, Cancelled, Chord, Disarmed, Started, StopRequest, Stopped};
use crate::so::hotkey::watcher::{KeySource, SourceError, TalkSink};
use crate::so::hotkey::{start_with, swallow_keys, swallow_set, Engine, Starter, ESC_GAP};
use crate::so::safety::approval::ChordKey;
use crate::so::safety::Controls;
use crate::so::settings::HotkeyChoice;
use crate::so::stt::sink::{Recorder, SpeechSink};
use handy_keys::{Hotkey, Key, KeyEvent, Modifiers};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const FN: Modifiers = Modifiers::FN;
const RC: Modifiers = Modifiers::CMD_RIGHT;
const NONE: Modifiers = Modifiers::empty();

fn modev(flags: Modifiers, down: bool, changed: Modifiers) -> KeyEvent {
    KeyEvent { modifiers: flags, key: None, is_key_down: down, changed_modifier: Some(changed) }
}
fn keyev(flags: Modifiers, key: Key, down: bool) -> KeyEvent {
    KeyEvent { modifiers: flags, key: Some(key), is_key_down: down, changed_modifier: None }
}

/// Engine + a base instant, without the Armed/Disarmed events (talk and chord events only).
struct Rig {
    e: Engine,
    t0: Instant,
    target: Modifiers,
}
impl Rig {
    fn new(choice: HotkeyChoice) -> Self {
        Rig { e: Engine::new(choice), t0: Instant::now(), target: choice.modifier() }
    }
    fn at(&self, ms: u64) -> Instant {
        self.t0 + Duration::from_millis(ms)
    }
    fn only(v: Vec<TalkEvent>) -> Vec<TalkEvent> {
        v.into_iter().filter(|e| !matches!(e, Armed | Disarmed)).collect()
    }
    fn down(&mut self, ms: u64) -> Vec<TalkEvent> {
        Self::only(self.e.feed(&modev(self.target, true, self.target), self.at(ms)))
    }
    fn up(&mut self, ms: u64) -> Vec<TalkEvent> {
        Self::only(self.e.feed(&modev(NONE, false, self.target), self.at(ms)))
    }
    fn key_held(&mut self, key: Key, down: bool, ms: u64) -> Vec<TalkEvent> {
        Self::only(self.e.feed(&keyev(self.target, key, down), self.at(ms)))
    }
    fn key_free(&mut self, key: Key, down: bool, ms: u64) -> Vec<TalkEvent> {
        Self::only(self.e.feed(&keyev(NONE, key, down), self.at(ms)))
    }
    fn tick(&mut self, ms: u64) -> Vec<TalkEvent> {
        Self::only(self.e.tick(self.at(ms)))
    }
}

/// (hotkey, the key the OS reports for "Enter" with that hotkey held, per the Y4 data)
fn enter_keys() -> Vec<(HotkeyChoice, Key)> {
    vec![(HotkeyChoice::Fn, Key::KeypadEnter), (HotkeyChoice::Fn, Key::Return), (HotkeyChoice::RightCmd, Key::Return), (HotkeyChoice::RightCmd, Key::KeypadEnter)]
}

// ---------- H1 / H2 / H3 ----------
#[test]
fn h1_hotkey_plus_return_is_a_chord_enter_with_the_press_start_and_never_a_talk() {
    for (choice, key) in enter_keys() {
        let mut r = Rig::new(choice);
        assert!(r.down(1000).is_empty());
        let began = r.at(1000);
        assert_eq!(r.key_held(key, true, 1050), vec![Chord(ChordKey::Enter, began)], "{choice:?} {key:?}");
        assert!(r.key_held(key, false, 1090).is_empty());
        assert!(r.tick(1400).is_empty(), "{choice:?}: no Started after 300 ms");
        assert!(r.tick(2000).is_empty());
        assert!(r.up(2100).is_empty(), "{choice:?}: the release after a chord ends nothing");
    }
}

#[test]
fn h2_keypad_enter_is_enter() {
    let mut r = Rig::new(HotkeyChoice::Fn);
    r.down(0);
    assert_eq!(r.key_held(Key::KeypadEnter, true, 30), vec![Chord(ChordKey::Enter, r.at(0))]);
}

#[test]
fn h3_hotkey_plus_esc_is_a_chord_esc() {
    for choice in [HotkeyChoice::Fn, HotkeyChoice::RightCmd] {
        let mut r = Rig::new(choice);
        r.down(500);
        assert_eq!(r.key_held(Key::Escape, true, 560), vec![Chord(ChordKey::Esc, r.at(500))], "{choice:?}");
        assert!(r.tick(1000).is_empty());
    }
}

// ---------- H4 ----------
#[test]
fn h4_key_repeats_and_a_second_enter_in_one_press_give_no_second_chord() {
    let mut r = Rig::new(HotkeyChoice::Fn);
    r.down(0);
    assert_eq!(r.key_held(Key::KeypadEnter, true, 40).len(), 1);
    assert!(r.key_held(Key::KeypadEnter, true, 80).is_empty(), "an auto-repeat");
    assert!(r.key_held(Key::KeypadEnter, true, 120).is_empty(), "another repeat");
    assert!(r.key_held(Key::KeypadEnter, false, 150).is_empty());
    assert!(r.key_held(Key::KeypadEnter, true, 200).is_empty(), "a 2nd Enter in the same press");
    assert!(r.key_held(Key::Escape, true, 250).is_empty(), "one chord per press, whichever key");
    assert!(r.up(300).is_empty());
    // the next press has its own chord, with its own start
    assert!(r.down(5000).is_empty());
    assert_eq!(r.key_held(Key::KeypadEnter, true, 5040), vec![Chord(ChordKey::Enter, r.at(5000))]);
}

// ---------- H5 ----------
#[test]
fn h5_plain_return_and_esc_are_no_chord_and_arrows_still_dirty_the_press() {
    for choice in [HotkeyChoice::Fn, HotkeyChoice::RightCmd] {
        let mut r = Rig::new(choice);
        assert!(r.key_free(Key::Return, true, 0).is_empty(), "plain Return: {choice:?}");
        assert!(r.key_free(Key::KeypadEnter, true, 10).is_empty());
        assert!(r.key_free(Key::Escape, true, 20).iter().all(|e| !matches!(e, Chord(..))), "plain Esc is never a chord");
    }
    for target in [FN, RC] {
        let t0 = Instant::now();
        let mut d = Detector::new(target);
        d.feed(&modev(target, true, target), t0);
        assert_eq!(d.feed(&keyev(target, Key::UpArrow, true), t0 + Duration::from_millis(30)), vec![DetOut::Dirty], "arrows dirty the press as before");
        let mut d = Detector::new(target);
        assert!(d.feed(&keyev(NONE, Key::Return, true), t0).is_empty());
        let out = d.feed(&keyev(NONE, Key::Escape, true), t0 + Duration::from_millis(10));
        assert_eq!(out, vec![DetOut::PlainEsc]);
    }
}

// ---------- H6 ----------
#[test]
fn h6_a_chord_after_the_hold_cancels_push_to_talk_and_reports_the_chord() {
    for (choice, key) in [(HotkeyChoice::Fn, Key::KeypadEnter), (HotkeyChoice::RightCmd, Key::Return), (HotkeyChoice::Fn, Key::Escape)] {
        let mut r = Rig::new(choice);
        r.down(0);
        assert_eq!(r.tick(310), vec![Started(PushToTalk)]);
        let out = r.key_held(key, true, 500);
        let want = if key == Key::Escape { ChordKey::Esc } else { ChordKey::Enter };
        assert!(out.contains(&Cancelled(PushToTalk)), "{choice:?} {key:?}: {out:?}");
        assert!(out.contains(&Chord(want, r.at(0))), "{choice:?} {key:?}: {out:?}");
        assert!(r.up(900).is_empty(), "nothing is stopped after the cancel");
    }
}

// ---------- H7 ----------
#[test]
fn h7_a_chord_in_free_talk_is_reported_and_the_talk_continues() {
    // chord in the 2nd press of the double-tap that started the free talk
    let mut r = Rig::new(HotkeyChoice::Fn);
    r.down(0);
    r.up(80);
    assert_eq!(r.down(250), vec![Started(FreeTalk)]);
    let out = r.key_held(Key::KeypadEnter, true, 290);
    assert!(out.contains(&Chord(ChordKey::Enter, r.at(250))) && !out.iter().any(|e| matches!(e, Cancelled(_) | Stopped(_))), "{out:?}");
    let out = r.up(320);
    assert!(!out.iter().any(|e| matches!(e, Cancelled(_) | Stopped(_))), "{out:?}");
    // chord in a later press of the running talk
    assert!(r.down(2000).is_empty());
    let out = r.key_held(Key::Escape, true, 2030);
    assert!(out.contains(&Chord(ChordKey::Esc, r.at(2000))) && !out.iter().any(|e| matches!(e, Cancelled(_) | Stopped(_))), "{out:?}");
    assert!(r.up(2060).is_empty(), "a press with a chord does not end the talk");
    // a clean tap still ends it
    assert!(r.down(4000).is_empty());
    assert_eq!(r.up(4060), vec![Stopped(FreeTalk)]);
}

// ---------- H8 ----------
#[test]
fn h8_two_plain_esc_within_500_ms_are_a_stop_request_501_ms_are_not() {
    assert_eq!(ESC_GAP, Duration::from_millis(500));
    let mut r = Rig::new(HotkeyChoice::Fn);
    assert!(r.key_free(Key::Escape, true, 0).is_empty());
    assert!(r.key_free(Key::Escape, false, 40).is_empty());
    assert_eq!(r.key_free(Key::Escape, true, 500), vec![StopRequest], "500 ms apart");
    let mut r = Rig::new(HotkeyChoice::Fn);
    assert!(r.key_free(Key::Escape, true, 0).is_empty());
    assert!(r.key_free(Key::Escape, false, 40).is_empty());
    assert!(r.key_free(Key::Escape, true, 501).is_empty(), "501 ms apart");
    assert!(r.key_free(Key::Escape, false, 540).is_empty());
    // a quick pair right after a slow one still counts (the 501 ms press is the new first Esc)
    assert_eq!(r.key_free(Key::Escape, true, 700), vec![StopRequest]);
}

// Review S2: Esc x 2 is two distinct presses; a held Esc (auto-repeat key-downs, no key-up) is one press.
#[test]
fn h8c_a_held_esc_with_repeat_key_downs_is_no_stop_request() {
    let mut r = Rig::new(HotkeyChoice::Fn);
    for ms in [0, 30, 60, 90, 375, 465, 555] {
        assert!(!r.key_free(Key::Escape, true, ms).contains(&StopRequest), "repeat down at {ms} ms");
    }
    // released, then two real presses: stop
    assert!(r.key_free(Key::Escape, false, 600).is_empty());
    assert!(r.key_free(Key::Escape, true, 1000).is_empty());
    assert!(r.key_free(Key::Escape, false, 1040).is_empty());
    assert_eq!(r.key_free(Key::Escape, true, 1200), vec![StopRequest]);
}

#[test]
fn h8c_three_repeat_downs_30_ms_apart_are_no_stop_request() {
    let mut r = Rig::new(HotkeyChoice::RightCmd);
    for ms in [0, 30, 60] {
        assert!(r.key_free(Key::Escape, true, ms).is_empty(), "down at {ms} ms");
    }
    assert!(r.key_free(Key::Escape, false, 100).is_empty());
}

#[test]
fn h8c_a_lost_key_up_cannot_disable_stop() {
    let mut r = Rig::new(HotkeyChoice::Fn);
    // Esc down, its key-up is lost; more than ESC_GAP later a new Esc down is a new press
    assert!(r.key_free(Key::Escape, true, 0).is_empty());
    assert!(r.key_free(Key::Escape, true, 600).is_empty(), "a new first press, not a stop");
    assert!(r.key_free(Key::Escape, false, 640).is_empty());
    assert_eq!(r.key_free(Key::Escape, true, 900), vec![StopRequest], "the second press within ESC_GAP");
}

// Review N3: only plain Esc counts; another modifier, or any other key between the two, breaks the pair.
#[test]
fn h8d_esc_with_another_modifier_held_does_not_count_toward_stop() {
    for m in [Modifiers::CMD_LEFT, Modifiers::OPT_LEFT, Modifiers::CTRL_LEFT, Modifiers::SHIFT_LEFT] {
        let mut r = Rig::new(HotkeyChoice::Fn);
        assert!(r.e.feed(&keyev(m, Key::Escape, true), r.at(0)).iter().all(|e| *e != StopRequest));
        r.e.feed(&keyev(m, Key::Escape, false), r.at(40));
        let out = r.e.feed(&keyev(m, Key::Escape, true), r.at(200));
        assert!(!out.contains(&StopRequest), "{m:?}+Esc twice: {out:?}");
        // and one such Esc does not pair with a plain one
        let mut r = Rig::new(HotkeyChoice::Fn);
        r.e.feed(&keyev(m, Key::Escape, true), r.at(0));
        r.e.feed(&keyev(m, Key::Escape, false), r.at(40));
        assert!(!r.key_free(Key::Escape, true, 200).contains(&StopRequest), "{m:?}+Esc then plain Esc");
    }
}

#[test]
fn h8d_any_other_key_down_between_the_two_escs_resets_the_pair() {
    for k in [Key::A, Key::Return, Key::UpArrow, Key::Space] {
        let mut r = Rig::new(HotkeyChoice::Fn);
        assert!(r.key_free(Key::Escape, true, 0).is_empty());
        assert!(r.key_free(Key::Escape, false, 30).is_empty());
        assert!(r.key_free(k, true, 100).is_empty());
        assert!(r.key_free(k, false, 130).is_empty());
        assert!(!r.key_free(Key::Escape, true, 200).contains(&StopRequest), "Esc, {k:?}, Esc");
    }
    // control: without the other key the same timing stops
    let mut r = Rig::new(HotkeyChoice::Fn);
    r.key_free(Key::Escape, true, 0);
    r.key_free(Key::Escape, false, 30);
    assert_eq!(r.key_free(Key::Escape, true, 200), vec![StopRequest]);
}

#[test]
fn h8_an_esc_with_the_hotkey_held_is_a_chord_and_does_not_count_as_a_stop_press() {
    let mut r = Rig::new(HotkeyChoice::Fn);
    r.down(0);
    assert_eq!(r.key_held(Key::Escape, true, 40).len(), 1, "the chord");
    r.up(80);
    assert!(r.key_free(Key::Escape, true, 300).is_empty(), "only one plain Esc so far: {:?}", r.t0);
    // and a plain Esc followed by a chord Esc is not a pair either
    let mut r = Rig::new(HotkeyChoice::RightCmd);
    assert!(r.key_free(Key::Escape, true, 0).is_empty());
    r.down(100);
    let out = r.key_held(Key::Escape, true, 140);
    assert!(!out.contains(&StopRequest), "{out:?}");
}

#[test]
fn h8_stop_request_is_never_raised_by_other_keys() {
    let mut r = Rig::new(HotkeyChoice::Fn);
    for (i, k) in [Key::Return, Key::Return, Key::UpArrow, Key::UpArrow, Key::A, Key::A].into_iter().enumerate() {
        assert!(!r.key_free(k, true, 100 * i as u64).contains(&StopRequest), "{k:?}");
    }
}

// ---------- H9 ----------
// The contents of the set ({target+Return, target+KeypadEnter, target+Escape}) cannot be read through the stubbed
// `swallow_set() -> Arc<dyn SwallowSet>` (fill/empty only); the matching rule is H11. Reported to the builder.
#[test]
fn h9_there_is_one_shared_swallow_set() {
    let a = swallow_set();
    let b = swallow_set();
    assert!(Arc::ptr_eq(&a, &b), "start()'s make closure and the desk must share the one set");
    a.fill();
    a.empty();
    a.empty();
    a.fill();
    a.fill();
    a.empty();
}

// Review S4/N1: the shipped set's contents, through `swallow_keys().entries()`. `SWALLOW` is process-global, so this
// is ONE test, run in its own process, and it leaves the set empty.
fn want(target: Modifiers) -> Vec<(Modifiers, Key)> {
    let mut v = vec![(target, Key::Return), (target, Key::KeypadEnter), (target, Key::Escape)];
    v.sort_by_key(|(m, k)| (m.bits(), format!("{k:?}")));
    v
}

#[test]
fn h9b_the_shipped_swallow_set_holds_exactly_target_plus_return_keypad_enter_and_esc() {
    run_isolated(module_path!(), "h9b_inner");
}
#[test]
#[ignore]
fn h9b_inner() {
    if !in_child() {
        return;
    }
    let keys = swallow_keys();
    let set = swallow_set();
    set.empty();
    assert!(keys.entries().is_empty(), "empty when not filled");
    // set_target while empty: stays empty (not filled by retargeting)
    keys.set_target(HotkeyChoice::Fn);
    assert!(keys.entries().is_empty());
    keys.set_target(HotkeyChoice::RightCmd);
    assert!(keys.entries().is_empty(), "set_target while empty must not fill");
    // Fn
    keys.set_target(HotkeyChoice::Fn);
    set.fill();
    assert_eq!(keys.entries(), want(FN), "Fn");
    set.fill();
    assert_eq!(keys.entries(), want(FN), "fill twice is the same set");
    // the real handy-keys matcher agrees with H11 on the shipped entries
    let hk = |v: &[(Modifiers, Key)]| v.iter().map(|(m, k)| Hotkey::new(*m, *k).unwrap()).collect::<Vec<_>>();
    let shipped = hk(&keys.entries());
    assert!(blocks(&shipped, FN, Some(Key::KeypadEnter)) && blocks(&shipped, FN, Some(Key::Escape)) && blocks(&shipped, FN, Some(Key::Return)));
    assert!(!blocks(&shipped, NONE, Some(Key::Return)) && !blocks(&shipped, NONE, Some(Key::Escape)) && !blocks(&shipped, NONE, Some(Key::KeypadEnter)));
    assert!(!blocks(&shipped, FN, Some(Key::UpArrow)) && !blocks(&shipped, RC, Some(Key::Return)));
    // retarget while filled: refilled for Right Cmd, no Fn entries left
    keys.set_target(HotkeyChoice::RightCmd);
    assert_eq!(keys.entries(), want(RC), "Right Cmd after set_target while filled");
    let shipped = hk(&keys.entries());
    assert!(blocks(&shipped, RC, Some(Key::Return)) && blocks(&shipped, RC, Some(Key::Escape)) && !blocks(&shipped, FN, Some(Key::KeypadEnter)));
    // back to Fn while filled
    keys.set_target(HotkeyChoice::Fn);
    assert_eq!(keys.entries(), want(FN));
    // empty
    set.empty();
    assert!(keys.entries().is_empty(), "empty after empty()");
    set.empty();
    assert!(keys.entries().is_empty());
    // fill for Right Cmd directly after empty
    keys.set_target(HotkeyChoice::RightCmd);
    set.fill();
    assert_eq!(keys.entries(), want(RC));
    set.empty();
    assert!(keys.entries().is_empty(), "left empty");
}

// ---------- H10: no key code or name in any log ----------
#[test]
fn h10_no_key_code_or_name_is_logged() {
    run_isolated(module_path!(), "h10_inner");
}
#[test]
#[ignore]
fn h10_inner() {
    if !in_child() {
        return;
    }
    install_capture();
    log::info!("h10 control record");
    for (choice, key) in enter_keys() {
        let mut r = Rig::new(choice);
        r.down(0);
        r.key_held(key, true, 40);
        r.key_held(Key::Escape, true, 60);
        r.up(100);
        r.key_free(Key::Escape, true, 1000);
        r.key_free(Key::Escape, true, 1200);
        r.key_free(Key::Return, true, 1300);
        r.down(2000);
        r.tick(2310);
        r.key_held(Key::Return, true, 2400);
        r.up(2500);
    }
    let recs = captured();
    assert!(recs.iter().any(|r| r.contains("h10 control record")), "capture works: {recs:?}");
    let bad = ["return", "escape", "esc", "enter", "keypadenter", "uparrow", "downarrow", "keycode", "vkcode"];
    for rec in &recs {
        for word in rec.to_lowercase().split(|c: char| !c.is_ascii_alphanumeric()) {
            assert!(!bad.contains(&word), "a key name was logged ({word}): {rec}");
        }
    }
}

// ---------- H11: the real handy-keys matcher against the Y4 data ----------
/// handy-keys' own rule (platform/state.rs `should_block`): a hotkey in the set blocks an event iff
/// `h.modifiers.matches(event_flags) && h.key == event_key`.
fn blocks(set: &[Hotkey], flags: Modifiers, key: Option<Key>) -> bool {
    set.iter().any(|h| h.modifiers.matches(flags) && h.key == key)
}
fn plan_set(target: Modifiers) -> Vec<Hotkey> {
    [Key::Return, Key::KeypadEnter, Key::Escape].into_iter().map(|k| Hotkey::new(target, k).unwrap()).collect()
}

#[test]
fn h11_the_swallow_set_matches_exactly_what_the_y4_flags_show() {
    let fn_set = plan_set(FN);
    let rc_set = plan_set(RC);
    // swallowed: Fn+Return (arrives as KeypadEnter, flags FN), Fn+Esc, Right Cmd+Return, Right Cmd+Esc
    assert!(blocks(&fn_set, FN, Some(Key::KeypadEnter)));
    assert!(blocks(&fn_set, FN, Some(Key::Escape)));
    assert!(blocks(&rc_set, RC, Some(Key::Return)));
    assert!(blocks(&rc_set, RC, Some(Key::Escape)));
    // the entry for KeypadEnter is required for Fn: Return alone would miss it
    assert!(!blocks(&[Hotkey::new(FN, Key::Return).unwrap()], FN, Some(Key::KeypadEnter)));
    // plain keys never match (flags 0), for both hotkeys
    for set in [&fn_set, &rc_set] {
        for key in [Key::Return, Key::KeypadEnter, Key::Escape] {
            assert!(!blocks(set, NONE, Some(key)), "plain {key:?} must pass through");
        }
    }
    // plain arrows carry the OS Fn flag; Fn+arrows keep UpArrow/DownArrow (not PageUp/PageDown): no entry, both hotkeys
    for set in [&fn_set, &rc_set] {
        for key in [Key::UpArrow, Key::DownArrow, Key::PageUp, Key::PageDown] {
            assert!(!blocks(set, FN, Some(key)), "{key:?} with FN");
            assert!(!blocks(set, NONE, Some(key)), "{key:?} plain");
        }
    }
    // the other hotkey's chords are not swallowed
    assert!(!blocks(&fn_set, RC, Some(Key::Return)));
    assert!(!blocks(&rc_set, FN, Some(Key::KeypadEnter)));
    // Left Cmd is not Right Cmd
    assert!(!blocks(&rc_set, Modifiers::CMD_LEFT, Some(Key::Return)));
}

// ---------- H12 / S9: Controls on the watcher thread ----------
struct ChanSource(Mutex<Receiver<KeyEvent>>);
impl KeySource for ChanSource {
    fn recv(&self) -> Result<KeyEvent, SourceError> {
        self.0.lock().unwrap().recv().map_err(|_| SourceError)
    }
}

fn speech_sink(controls: Arc<dyn Controls>, rec: Arc<dyn Recorder>) -> Arc<SpeechSink> {
    let log = Arc::new(Log::default());
    let tr = Arc::new(FakeTr { log, result: Mutex::new(Ok("hello there".into())), delay: Mutex::new(Duration::ZERO) });
    Arc::new(
        SpeechSink::new(rec, tr, Arc::new(FakePanel::default()), FakeClock::new(), Arc::new(FakeTap), Arc::new(FakeStopper), Box::new(|| HotkeyChoice::Fn)).with_controls(controls),
    )
}
fn fake_rec() -> Arc<dyn Recorder> {
    Arc::new(FakeRec { samples: Mutex::new(Some(vec![0.1; SAMPLES])) })
}

struct Watching {
    starter: Starter,
    tx: Sender<KeyEvent>,
    clock: Arc<FakeClock>,
    sink: Arc<dyn TalkSink>,
    panel: Arc<FakePanel>,
    rx: Arc<Mutex<Option<Receiver<KeyEvent>>>>,
}
impl Watching {
    fn new(controls: Arc<dyn Controls>) -> Self {
        let (tx, rx) = channel();
        let w = Watching {
            starter: Starter::new(),
            tx,
            clock: FakeClock::new(),
            sink: speech_sink(controls, fake_rec()),
            panel: Arc::new(FakePanel::default()),
            rx: Arc::new(Mutex::new(Some(rx))),
        };
        w.start();
        w
    }
    /// (Re)start the watcher, as `start()` does when `is_started` is false.
    fn start(&self) {
        let rx = self.rx.clone();
        let make = move || -> Result<Box<dyn KeySource>, SourceError> {
            let r = rx.lock().unwrap().take().ok_or(SourceError)?;
            Ok(Box::new(ChanSource(Mutex::new(r))))
        };
        start_with(&self.starter, HotkeyChoice::Fn, &make, self.sink.clone(), self.panel.clone(), self.clock.clone()).expect("the watcher starts");
    }
    fn esc_esc(&self, at_ms: u64) {
        self.clock.set(at_ms);
        self.tx.send(keyev(NONE, Key::Escape, true)).unwrap();
        self.tx.send(keyev(NONE, Key::Escape, false)).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        self.clock.set(at_ms + 100);
        self.tx.send(keyev(NONE, Key::Escape, true)).unwrap();
        self.tx.send(keyev(NONE, Key::Escape, false)).unwrap();
    }
}

#[test]
fn h12_a_controls_call_that_panics_does_not_end_the_watcher_and_the_next_esc_esc_still_stops() {
    let c = FakeControls::new();
    c.panic_on_stop.store(true, Ordering::SeqCst);
    let w = Watching::new(c.clone());
    w.esc_esc(1000);
    wait("the first stop reached Controls", || c.stops.load(Ordering::SeqCst) == 1);
    std::thread::sleep(Duration::from_millis(30));
    if !w.starter.is_started() {
        // the allowed alternative: the watcher cleared `alive`, and start() restarts it
        let (tx2, rx2) = channel();
        *w.rx.lock().unwrap() = Some(rx2);
        let w2 = Watching { tx: tx2, ..w };
        w2.start();
        w2.esc_esc(5000);
        wait("the stop after a restart", || c.stops.load(Ordering::SeqCst) == 2);
        return;
    }
    w.esc_esc(5000);
    wait("the next Esc x 2 still stops", || c.stops.load(Ordering::SeqCst) == 2);
    assert!(w.starter.is_started());
}

#[test]
fn h12_a_chord_that_panics_in_controls_does_not_end_the_watcher() {
    let c = FakeControls::new();
    c.panic_on_chord.store(true, Ordering::SeqCst);
    let w = Watching::new(c.clone());
    w.clock.set(100);
    w.tx.send(modev(FN, true, FN)).unwrap();
    w.tx.send(keyev(FN, Key::KeypadEnter, true)).unwrap();
    wait("the chord reached Controls", || c.chords.lock().unwrap().len() == 1);
    std::thread::sleep(Duration::from_millis(30));
    assert!(w.starter.is_started(), "a panic in Controls must not end the watcher thread");
    assert_eq!(c.chords.lock().unwrap()[0].0, ChordKey::Enter);
}

// ---------- S9: the sink hands Chord / StopRequest to Controls directly ----------
struct SlowRec {
    held: Mutex<bool>,
    cv: Condvar,
    started: AtomicBool,
}
impl SlowRec {
    fn release(&self) {
        *self.held.lock().unwrap() = false;
        self.cv.notify_all();
    }
}
impl Recorder for SlowRec {
    fn start(&self) -> Result<(), String> {
        self.started.store(true, Ordering::SeqCst);
        let mut g = self.held.lock().unwrap();
        let t = Instant::now();
        while *g && t.elapsed() < Duration::from_secs(5) {
            g = self.cv.wait_timeout(g, Duration::from_millis(20)).unwrap().0;
        }
        Ok(())
    }
    fn stop(&self) -> Option<Vec<f32>> {
        None
    }
    fn cancel(&self) {}
}

#[test]
fn s9_stop_request_and_chords_reach_controls_at_once_although_the_speech_worker_is_stuck() {
    let c = FakeControls::new();
    let rec = Arc::new(SlowRec { held: Mutex::new(true), cv: Condvar::new(), started: AtomicBool::new(false) });
    let sink = speech_sink(c.clone(), rec.clone());
    sink.on_event(Armed);
    sink.on_event(Started(PushToTalk));
    wait("the worker is inside the slow recorder", || rec.started.load(Ordering::SeqCst));
    let t = Instant::now();
    sink.on_event(StopRequest);
    let began = Instant::now();
    sink.on_event(Chord(ChordKey::Enter, began));
    wait_until("Controls::stop was called", Duration::from_millis(500), || c.stops.load(Ordering::SeqCst) == 1);
    wait_until("Controls::chord was called", Duration::from_millis(500), || c.chords.lock().unwrap().len() == 1);
    assert!(t.elapsed() < Duration::from_secs(1), "stop reaches Controls within 1 s although the worker is blocked");
    assert_eq!(c.chords.lock().unwrap()[0], (ChordKey::Enter, began));
    rec.release();
    sink.on_event(Cancelled(PushToTalk));
}

#[test]
fn s9_without_controls_a_stop_request_and_a_chord_do_nothing_and_do_not_panic() {
    let log = Arc::new(Log::default());
    let tr = Arc::new(FakeTr { log, result: Mutex::new(Ok("hi".into())), delay: Mutex::new(Duration::ZERO) });
    let sink = SpeechSink::new(fake_rec(), tr, Arc::new(FakePanel::default()), FakeClock::new(), Arc::new(FakeTap), Arc::new(FakeStopper), Box::new(|| HotkeyChoice::Fn));
    sink.on_event(StopRequest);
    sink.on_event(Chord(ChordKey::Esc, Instant::now()));
}

// Review N2: the fallback PanelSink must not let a Chord or StopRequest cancel a pending "hide later".
// (Moved here from panel_tests.rs so that file stays at its step-3 content.)
#[test]
fn n2_chord_and_stop_request_do_not_cancel_a_pending_hide() {
    use super::rules_support::Op;
    use crate::so::panel::PanelSink;
    let panel = Arc::new(FakePanel::default());
    let sink = PanelSink::new(panel.clone(), Box::new(|| HotkeyChoice::Fn));
    sink.on_event(Stopped(PushToTalk));
    assert_eq!(panel.texts(), vec!["Stopped".to_string()]);
    sink.on_event(Chord(ChordKey::Enter, Instant::now()));
    sink.on_event(StopRequest);
    sink.on_event(Chord(ChordKey::Esc, Instant::now()));
    assert_eq!(panel.shows().len(), 1, "neither event writes the panel");
    wait_until("the 3 s hide still fires", Duration::from_secs(6), || panel.ops().iter().any(|o| matches!(o, Op::Hide)));
}
