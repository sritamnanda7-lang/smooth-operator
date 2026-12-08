// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 7a increment 6: guards for the pieces `real.rs` wires together, testable today without an `AppHandle`.
//! They pass now and must keep passing after the wiring. The wiring itself is in `wire_seam_tests.rs` (gated until the
//! builder adds the seams) and in the static checks of `tests/strip-checks/tests/step7a_checks.rs` (W1-W6, red now).
//! Plan: draft/step-7a-plan.md (f), (g), (p), M8.
use super::exec_support::*;
use super::rules_support::{wait, FakeClock};
use crate::so::brain::plan::Step;
use super::rules_support::{in_child, run_isolated};
use crate::so::hotkey::{swallow_keys, swallow_set};
use crate::so::safety::approval::{ChordKey, Decision, Desk, Parked};
use crate::so::settings::HotkeyChoice;
use std::sync::Arc;

fn docs_parked() -> Parked {
    let steps: Vec<Step> = vec![docs("WWII")];
    Parked { steps, at: 0, draft: Some(DRAFT.into()), cal: None, retries: 0, task: 1 }
}
fn press(clock: &FakeClock, desk: &Desk, id: u64, k: ChordKey) -> Decision {
    desk.shown(id);
    let at = elapsed_ms(clock);
    let began = clock.at(at + 700);
    clock.set(at + 750);
    desk.chord(k, began)
}

/// The shipped swallow set (`swallow_set()`, the one the key watcher swallows with) driven by a real `Desk`: filled
/// after a park, emptied after decide / expire / stop, still filled (not doubled) after a replace. `SWALLOW` is
/// process-global, so this runs alone in a child process (like H9b) and leaves the set empty.
#[test]
fn the_shipped_swallow_set_follows_the_desk_through_park_decide_expire_stop_and_replace() {
    run_isolated(module_path!(), "swallow_inner");
}

#[test]
#[ignore]
fn swallow_inner() {
    if !in_child() {
        return;
    }
    let keys = swallow_keys();
    swallow_set().empty();
    keys.set_target(HotkeyChoice::Fn);
    let clock = FakeClock::new();
    let desk = Desk::new(approval_cfg(), clock.clone(), swallow_set(), FakeActivity::new(), Arc::new(|| false));
    assert!(keys.entries().is_empty());
    let id = desk.park(docs_parked());
    assert_eq!(keys.entries().len(), 3, "exactly Return, KeypadEnter, Escape: {:?}", keys.entries());
    // replaced: still filled, not doubled
    let id2 = desk.park(docs_parked());
    assert_ne!(id, id2);
    assert_eq!(keys.entries().len(), 3, "a replace keeps one set of three");
    // decide: approve
    assert!(matches!(press(&clock, &desk, id2, ChordKey::Enter), Decision::Granted(_)));
    assert!(keys.entries().is_empty(), "emptied by the decision");
    // decide: skip
    let id3 = desk.park(docs_parked());
    assert!(matches!(press(&clock, &desk, id3, ChordKey::Esc), Decision::Skipped { .. }));
    assert!(keys.entries().is_empty(), "emptied by a skip");
    // stop
    desk.park(docs_parked());
    assert_eq!(keys.entries().len(), 3);
    assert!(desk.clear());
    assert!(keys.entries().is_empty(), "emptied by stop");
    // expiry
    desk.park(docs_parked());
    clock.set(elapsed_ms(&clock) + 601_000);
    // Either this call expires it, or the desk's own expiry thread got there first (race, like review inc 4 SF4):
    // in both cases the approval is gone and the set is empty.
    let _ = desk.expire_due();
    wait("emptied by expiry", || desk.parked().is_none() && keys.entries().is_empty());
    // the hotkey changes while filled: the set follows
    desk.park(docs_parked());
    keys.set_target(HotkeyChoice::RightCmd);
    assert_eq!(keys.entries().len(), 3);
    assert!(keys.entries().iter().all(|(m, _)| *m == HotkeyChoice::RightCmd.modifier()), "follows set_target");
    assert!(desk.clear());
    assert!(keys.entries().is_empty(), "left empty");
}

// ---------- M8: no idle thread (Linux: the child counts its own OS threads by name) ----------
#[cfg(target_os = "linux")]
const WATCHED: [&str; 5] = ["so-approval", "so-resume", "so-draft", "so-keyget", "so-prune"];

#[cfg(target_os = "linux")]
fn live_threads() -> Vec<String> {
    let mut v = vec![];
    for e in std::fs::read_dir("/proc/self/task").unwrap().flatten() {
        if let Ok(n) = std::fs::read_to_string(e.path().join("comm")) {
            let n = n.trim().to_string();
            if WATCHED.contains(&n.as_str()) {
                v.push(n);
            }
        }
    }
    v
}

/// M8 (plan (p)): after a task ends with nothing pending, no approval / resume / draft / keyget / prune thread is left.
/// Runs alone in a child process, so the other tests' threads are not counted. On macOS there is no thread-name
/// reader here: the rig row M8 (`idle-ram.sh` after a task and with an approval pending) covers it.
#[cfg(target_os = "linux")]
#[test]
fn m8_no_idle_thread_remains_after_a_task_ends_with_nothing_pending() {
    super::rules_support::run_isolated(module_path!(), "m8_child");
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "runs in a child process via m8_no_idle_thread_remains_after_a_task_ends_with_nothing_pending"]
fn m8_child() {
    use crate::so::safety::activity::FileActivity;
    use crate::so::safety::Controls;
    assert!(super::rules_support::in_child());
    let r = Rig::new();
    let tmp = tempfile::tempdir().unwrap();
    let _file_log = FileActivity::new(tmp.path().join("activity"), FakeWall::india()); // starts and ends so-prune
    let (ctl, ui) = controls_on(&r);
    // task 1 parks (so-draft ran, so-approval lives while pending)
    let rep = r.run(&[docs("WWII")]);
    assert!(rep.awaiting.is_some());
    assert!(live_threads().contains(&"so-approval".to_string()), "the expiry thread lives while an approval is pending");
    // approve through the real controls: so-resume runs the rest of the task
    r.browser.script(vec![ok(crate::so::link::protocol::ResultCode::EditorOpen), ok(crate::so::link::protocol::ResultCode::EditorOpen)]);
    let (id, _) = r.desk.parked().unwrap();
    r.desk.shown(id);
    let at = elapsed_ms(&r.clock);
    r.clock.set(at + 750);
    ctl.chord(ChordKey::Enter, r.clock.at(at + 700));
    wait("the resumed task showed its result", || !ui.texts().is_empty());
    wait("nothing is pending and no helper thread is left", || live_threads().is_empty() && r.desk.parked().is_none());
    // a skipped approval and a stopped task leave nothing behind either
    r.run(&[docs("again")]);
    let (id, _) = r.desk.parked().unwrap();
    r.desk.shown(id);
    let at = elapsed_ms(&r.clock);
    r.clock.set(at + 750);
    ctl.chord(ChordKey::Esc, r.clock.at(at + 700));
    wait("no helper thread after a skip", || live_threads().is_empty());
    r.run(&[docs("third")]);
    assert!(ctl.stop());
    wait("no helper thread after a stop", || live_threads().is_empty());
}
