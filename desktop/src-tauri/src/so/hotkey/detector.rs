// SPDX-License-Identifier: FSL-1.1-MIT
//! Pure key-state detector (rewrite of the spike detector). Time is passed in, never read.
//! Tests: `so/tests/hotkey_tests.rs` (T29 here; T1-T15, T28, T30 through `Engine`).
//!
//! Contract the tests check:
//! - State comes from `ev.modifiers.contains(target)` on EVERY event (not from `changed_modifier`).
//!   down-while-down is ignored; up-while-Idle is ignored; flags show target up while we think it is
//!   down = a release.
//! - `Down`: a clean press began (target in flags, no other modifier held). Also sent for the 2nd press
//!   of a double-tap (then followed by `DoubleTap` in the same output).
//! - `Hold`: the press is still down 300 ms after `Down` (from `tick`).
//! - `Release{clean}`: target released after a `Down`; `clean` = no `Dirty` happened during that press.
//! - `Dirty`: during a press, any other key or modifier went down (except Enter/Esc/KeypadEnter, which
//!   never count). Also sent when a key goes down between a tap and its 2nd press (breaks the double-tap).
//!   Never sent when nothing is pending (e.g. Right Cmd+C after the 2nd release).
//! - `Chord(k)` (7a): Return/KeypadEnter (`Enter`) or Escape (`Esc`) went down while the target is held; one
//!   per press (repeats and a 2nd key are ignored). A chord press is never a hold or a tap.
//! - `PlainEsc` (7a): a new Escape press (no modifier held, not an auto-repeat while held) (the engine pairs two within `ESC_GAP`).
//! - `DoubleTap`: 2nd clean press started <= 400 ms after the first tap was released (tap = < 300 ms, clean).
//! - A press that starts with another modifier already held, or with the Left variant, gives nothing.
//! - `TapExpired`: a clean tap was not followed by a 2nd press within 400 ms (once, from `tick`).
//! - `needs_tick()` is true only while a press is pending the 300 ms hold timer or a tap's window is open.

use crate::so::safety::approval::ChordKey;
use handy_keys::{Key, KeyEvent, Modifiers};
use std::time::{Duration, Instant};

pub const HOLD_AFTER: Duration = Duration::from_millis(300);
pub const DOUBLE_TAP_GAP: Duration = Duration::from_millis(400);
/// Two plain Esc presses at most this far apart mean "stop" (7a).
pub const ESC_GAP: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetOut {
    Down,
    Hold,
    Release { clean: bool },
    Dirty,
    DoubleTap,
    /// A lone tap's 400 ms double-tap window ran out (sent once, from `tick`).
    TapExpired,
    /// 7a: Enter or Esc went down while the hotkey is held (one per press).
    Chord(ChordKey),
    /// 7a: Esc went down with the hotkey up (two within `ESC_GAP` = stop).
    PlainEsc,
}

/// Where the target key is, as far as we know. (A Rust `enum` is a type that is exactly one of a
/// fixed list of options; `match` then handles each option.)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Target key up.
    Up,
    /// Target key is down but we do not track it (another modifier was already held, or we missed
    /// its key-down). Produces nothing until the flags show it released.
    Ignored,
    /// A clean press is in progress.
    Down {
        start: Instant,
        hold_sent: bool,
        dirty: bool,
        /// This is the 2nd press of a double-tap (no hold timer needed).
        second: bool,
        /// A chord (Enter / Esc) was sent for this press: no hold, no tap, no 2nd chord.
        chord: bool,
    },
}

pub struct Detector {
    target: Modifiers,
    phase: Phase,
    /// Release time of a clean short tap that may become the 1st half of a double-tap.
    last_tap: Option<Instant>,
    /// Time of the latest Esc key-down while Esc is believed held (set on down, cleared on up). A repeat
    /// down while held is not a new press; one older than `ESC_GAP` counts as released (a lost key-up).
    esc_down: Option<Instant>,
}

/// Enter / Esc are the approve / skip keys: they never count as "another key". (`matches!` is a
/// shorthand `match` that answers yes/no.)
fn is_approve_or_cancel(key: Option<Key>) -> bool {
    chord_of(key).is_some()
}

/// Return and KeypadEnter (Fn+Return arrives as KeypadEnter) are `Enter`; Escape is `Esc`.
fn chord_of(key: Option<Key>) -> Option<ChordKey> {
    match key {
        Some(Key::Return) | Some(Key::KeypadEnter) => Some(ChordKey::Enter),
        Some(Key::Escape) => Some(ChordKey::Esc),
        _ => None,
    }
}

impl Detector {
    pub fn new(target: Modifiers) -> Self {
        Detector {
            target,
            phase: Phase::Up,
            last_tap: None,
            esc_down: None,
        }
    }

    /// Modifiers that count as "another modifier". Fn is ignored unless it is the target: macOS
    /// sets the Fn flag on arrow and F keys by itself.
    fn others(&self, flags: Modifiers) -> Modifiers {
        let mut o = flags.difference(self.target);
        if self.target != Modifiers::FN {
            o = o.difference(Modifiers::FN);
        }
        o
    }

    /// True if this event is a key (or another modifier) going down that is not the target and
    /// not Enter/Esc.
    fn is_other_down(&self, ev: &KeyEvent) -> bool {
        if !ev.is_key_down {
            return false;
        }
        match ev.key {
            Some(_) => !is_approve_or_cancel(ev.key),
            None => match ev.changed_modifier {
                Some(m) => {
                    m != self.target && !(m == Modifiers::FN && self.target != Modifiers::FN)
                }
                None => false,
            },
        }
    }

    /// Feed one key event. State comes from the OS flags on every event (`ev.modifiers`), so a
    /// lost key-up is noticed at the next event of any kind. Returns what became true.
    pub fn feed(&mut self, ev: &KeyEvent, now: Instant) -> Vec<DetOut> {
        let mut out = Vec::new();
        // A hold that nobody ticked yet (the release arrived first) still counts as a hold.
        out.extend(self.tick(now));
        let down_now = ev.modifiers.contains(self.target);
        // Esc press tracking: a down while Esc is held (auto-repeat) is not a new press.
        let mut esc_repeat = false;
        if ev.key == Some(Key::Escape) {
            if ev.is_key_down {
                esc_repeat = self.esc_down.is_some_and(|t| now.saturating_duration_since(t) <= ESC_GAP);
                self.esc_down = Some(now);
            } else {
                self.esc_down = None;
            }
        }

        match self.phase {
            Phase::Down {
                start,
                hold_sent,
                dirty,
                second,
                chord,
            } => {
                if !down_now {
                    // Released (also when the key-up event itself was lost).
                    out.push(DetOut::Release { clean: !dirty });
                    let tap = !dirty
                        && !hold_sent
                        && !second
                        && !chord
                        && now.duration_since(start) < HOLD_AFTER;
                    self.last_tap = if tap { Some(now) } else { None };
                    self.phase = Phase::Up;
                } else if let Some(k) = chord_of(ev.key).filter(|_| ev.is_key_down && !chord) {
                    self.phase = Phase::Down {
                        start,
                        hold_sent,
                        dirty,
                        second,
                        chord: true,
                    };
                    out.push(DetOut::Chord(k));
                } else if !dirty && self.is_other_down(ev) {
                    self.phase = Phase::Down {
                        start,
                        hold_sent,
                        dirty: true,
                        second,
                        chord,
                    };
                    out.push(DetOut::Dirty);
                }
            }
            Phase::Ignored => {
                if !down_now {
                    self.phase = Phase::Up;
                }
            }
            Phase::Up => {
                // Never trust `is_key_down` for the target: handy-keys derives it for Fn from a stored
                // toggle that one lost event inverts for good. The OS flags (`down_now`) decide.
                let target_press = ev.key.is_none() && ev.changed_modifier == Some(self.target);
                if down_now && target_press {
                    if self.others(ev.modifiers).is_empty() {
                        let second = self
                            .last_tap
                            .is_some_and(|t| now.duration_since(t) <= DOUBLE_TAP_GAP);
                        self.last_tap = None;
                        self.phase = Phase::Down {
                            start: now,
                            hold_sent: false,
                            dirty: false,
                            second,
                            chord: false,
                        };
                        out.push(DetOut::Down);
                        if second {
                            out.push(DetOut::DoubleTap);
                        }
                    } else {
                        self.forget_pending_tap(&mut out);
                        self.phase = Phase::Ignored;
                    }
                } else if down_now && ev.key.is_none() {
                    // Target shows as down but we never saw it go down.
                    self.forget_pending_tap(&mut out);
                    self.phase = Phase::Ignored;
                } else if ev.is_key_down && ev.key == Some(Key::Escape) && ev.modifiers.is_empty() {
                    // Plain Esc (no modifier at all): a new press (not a repeat) is paired by the engine into a stop.
                    if !esc_repeat {
                            out.push(DetOut::PlainEsc);
                    }
                } else if self.is_other_down(ev) && self.last_tap.is_some() {
                    // Something else was pressed between the two taps: no double-tap.
                    self.last_tap = None;
                    out.push(DetOut::Dirty);
                }
            }
        }
        out
    }

    /// Drop a pending tap and say so (`TapExpired`), so the session never waits for a 2nd tap that
    /// can no longer come (it would stay armed with the microphone open).
    fn forget_pending_tap(&mut self, out: &mut Vec<DetOut>) {
        if self.last_tap.take().is_some() {
            out.push(DetOut::TapExpired);
        }
    }

    /// Call while `needs_tick()` so a hold is noticed while the key is still down.
    pub fn tick(&mut self, now: Instant) -> Vec<DetOut> {
        if matches!(self.phase, Phase::Up) {
            if let Some(tap) = self.last_tap {
                if now.saturating_duration_since(tap) > DOUBLE_TAP_GAP {
                    self.last_tap = None;
                    return vec![DetOut::TapExpired];
                }
            }
        }
        if let Phase::Down {
            start,
            hold_sent: false,
            dirty: false,
            second: false,
            chord: false,
        } = self.phase
        {
            if now.duration_since(start) >= HOLD_AFTER {
                self.phase = Phase::Down {
                    start,
                    hold_sent: true,
                    dirty: false,
                    second: false,
                    chord: false,
                };
                return vec![DetOut::Hold];
            }
        }
        Vec::new()
    }

    /// True while a press waits for the 300 ms hold timer, or a lone tap waits for its 400 ms window.
    pub fn needs_tick(&self) -> bool {
        matches!(
            self.phase,
            Phase::Down {
                hold_sent: false,
                dirty: false,
                second: false,
                chord: false,
                ..
            }
        ) || (matches!(self.phase, Phase::Up) && self.last_tap.is_some())
    }

    /// Forget a remembered tap (used after a free-talk ends so the ending tap cannot start a new double-tap).
    pub fn forget_tap(&mut self) {
        self.last_tap = None;
    }
}
