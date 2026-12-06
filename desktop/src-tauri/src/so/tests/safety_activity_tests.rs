// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 7a G1-G6 (activity log) and T2's testable part. Real files in a temp dir, a scripted wall clock, no real
//! waiting beyond short polls. Plan: draft/step-7a-plan.md (l), (m); FQ7.
//!
//! T1/T2 (tray item, `on_menu`) need a real `AppHandle`; the stubs give no seam for one, so they stay manual (M-rows)
//! and are reported.
use super::exec_support::{dt, FakeWall};
use super::rules_support::wait;
use crate::so::safety::activity::{clear, prune, Activity, Ev, FileActivity, CLEAR_MENU_ID, CLEAR_MENU_TEXT, KEEP_DAYS};
use chrono::NaiveDate;
use std::fs;
use std::path::Path;
use std::sync::Arc;

fn wall_at(y: i32, m: u32, d: u32) -> Arc<FakeWall> {
    FakeWall::at(dt(y, m, d, 10, 0), 0)
}
fn unix(y: i32, m: u32, d: u32, h: u32, min: u32) -> i64 {
    NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, min, 0).unwrap().and_utc().timestamp()
}
fn files(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir).map(|r| r.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).collect()).unwrap_or_default();
    v.sort();
    v
}
fn lines_of(path: &Path) -> Vec<String> {
    fs::read_to_string(path).unwrap().lines().map(|l| l.to_string()).collect()
}
fn touch(dir: &Path, name: &str) {
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join(name), "{\"ts\":1,\"ev\":1,\"task\":1,\"act\":1,\"op\":1,\"res\":1}\n").unwrap();
}
fn day_file(y: i32, m: u32, d: u32) -> String {
    format!("activity-{y:04}-{m:02}-{d:02}.jsonl")
}

// ---------- G1 ----------
#[test]
fn g1_a_line_is_one_json_object_of_integers_in_a_fixed_order() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("activity");
    let a = FileActivity::new(dir.clone(), wall_at(2026, 11, 15));
    a.record(Ev::Parked, 12, 6, 5, 71);
    a.record(Ev::Approved, 12, 6, 5, 71);
    let ls = lines_of(&dir.join(day_file(2026, 11, 15)));
    assert_eq!(ls.len(), 2);
    let re = regex::Regex::new(r#"^\{"ts":\d+,"ev":\d+,"task":\d+,"act":\d+,"op":\d+,"res":\d+\}$"#).unwrap();
    for l in &ls {
        assert!(re.is_match(l), "{l}");
    }
    let ts = unix(2026, 11, 15, 10, 0);
    assert_eq!(ls[0], format!(r#"{{"ts":{ts},"ev":3,"task":12,"act":6,"op":5,"res":71}}"#), "Parked = 3");
    assert_eq!(ls[1], format!(r#"{{"ts":{ts},"ev":4,"task":12,"act":6,"op":5,"res":71}}"#), "Approved = 4");
}

#[test]
fn g1_the_event_codes_are_the_plan_numbers() {
    let want = [
        (Ev::TaskStart, 1u8),
        (Ev::Step, 2),
        (Ev::Parked, 3),
        (Ev::Approved, 4),
        (Ev::Skipped, 5),
        (Ev::Expired, 6),
        (Ev::Replaced, 7),
        (Ev::Stopped, 8),
        (Ev::Blocked, 9),
        (Ev::Denied, 11),
    ];
    for (e, n) in want {
        assert_eq!(e as u8, n, "{e:?}");
    }
}

#[test]
fn g1_many_threads_never_interleave_a_line() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("a");
    let a = Arc::new(FileActivity::new(dir.clone(), wall_at(2026, 11, 15)));
    let hs: Vec<_> = (0..6u32)
        .map(|t| {
            let a = a.clone();
            std::thread::spawn(move || {
                for i in 0..40u32 {
                    a.record(Ev::Step, t, 1, 2, (i % 90) as u8);
                }
            })
        })
        .collect();
    for h in hs {
        h.join().unwrap();
    }
    let ls = lines_of(&dir.join(day_file(2026, 11, 15)));
    assert_eq!(ls.len(), 240);
    let re = regex::Regex::new(r#"^\{"ts":\d+,"ev":\d+,"task":\d+,"act":\d+,"op":\d+,"res":\d+\}$"#).unwrap();
    assert!(ls.iter().all(|l| re.is_match(l)));
}

// ---------- G2 ----------
#[test]
fn g2_the_file_is_named_by_local_day_and_a_new_day_is_a_new_file() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("activity");
    let wall = wall_at(2026, 11, 15);
    let a = FileActivity::new(dir.clone(), wall.clone());
    a.record(Ev::TaskStart, 1, 0, 0, 0);
    *wall.now.lock().unwrap() = dt(2026, 11, 16, 0, 5);
    a.record(Ev::TaskStart, 2, 0, 0, 0);
    let names: Vec<String> = files(&dir).into_iter().filter(|n| n.starts_with("activity-")).collect();
    assert_eq!(names, vec![day_file(2026, 11, 15), day_file(2026, 11, 16)]);
}

#[cfg(unix)]
#[test]
fn g2_directory_is_0700_and_files_are_0600() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("activity");
    let a = FileActivity::new(dir.clone(), wall_at(2026, 11, 15));
    a.record(Ev::TaskStart, 1, 0, 0, 0);
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&dir), 0o700);
    assert_eq!(mode(&dir.join(day_file(2026, 11, 15))), 0o600);
}

// ---------- G3 ----------
#[test]
fn g3_prune_deletes_files_older_than_30_days_and_keeps_30() {
    assert_eq!(KEEP_DAYS, 30);
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let today = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
    // 2026-12-15 minus 30 days = 2026-11-15 (kept); minus 31 = 2026-11-14 (gone)
    for name in [day_file(2026, 11, 14), day_file(2026, 11, 15), day_file(2026, 12, 15), day_file(2026, 1, 1)] {
        touch(dir, &name);
    }
    touch(dir, "notes.txt");
    let n = prune(dir, today).unwrap();
    assert_eq!(n, 2, "31 days and a year old");
    assert_eq!(files(dir), vec![day_file(2026, 11, 15), day_file(2026, 12, 15), "notes.txt".to_string()]);
    assert_eq!(prune(dir, today).unwrap(), 0);
}

#[test]
fn g3_a_missing_directory_is_not_an_error_for_prune_or_it_is_ok_zero() {
    let tmp = tempfile::tempdir().unwrap();
    let r = prune(&tmp.path().join("nope"), NaiveDate::from_ymd_opt(2026, 12, 15).unwrap());
    assert!(matches!(r, Ok(0)) || r.is_err(), "no panic either way");
}

#[test]
fn g3_old_files_are_pruned_at_startup_off_the_calling_thread_and_on_a_day_change() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("activity");
    touch(&dir, &day_file(2026, 10, 1));
    touch(&dir, &day_file(2026, 11, 10));
    let wall = wall_at(2026, 11, 15);
    let a = FileActivity::new(dir.clone(), wall.clone());
    let d2 = dir.clone();
    wait("the startup prune removed the 45-day-old file", || !d2.join(day_file(2026, 10, 1)).exists());
    assert!(dir.join(day_file(2026, 11, 10)).exists(), "a 5-day-old file stays");
    a.record(Ev::TaskStart, 1, 0, 0, 0);
    // a day change: the 2026-11-10 file is 36 days old on 2026-12-16
    *wall.now.lock().unwrap() = dt(2026, 12, 16, 0, 1);
    a.record(Ev::TaskStart, 2, 0, 0, 0);
    let d3 = dir.clone();
    wait("the day-change prune removed the 36-day-old file", || !d3.join(day_file(2026, 11, 10)).exists());
    assert!(dir.join(day_file(2026, 12, 16)).exists());
}

#[test]
fn g3_same_day_records_never_prune_again_and_a_day_change_prunes_by_the_new_day_with_30_days_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("activity");
    let wall = wall_at(2026, 11, 15);
    let a = FileActivity::new(dir.clone(), wall.clone());
    a.record(Ev::TaskStart, 1, 0, 0, 0);
    std::thread::sleep(std::time::Duration::from_millis(30)); // the startup prune is done
    // an old file appears after startup; records on the same day leave it alone (no prune per record)
    touch(&dir, &day_file(2026, 10, 1));
    *wall.now.lock().unwrap() = dt(2026, 11, 15, 23, 59);
    a.record(Ev::TaskStart, 2, 0, 0, 0);
    std::thread::sleep(std::time::Duration::from_millis(30));
    assert!(dir.join(day_file(2026, 10, 1)).exists(), "same day: no prune");
    // the day changes: 2026-12-15 -> files older than 30 days go (11-15 is 30 days old: kept; 11-14 is 31: gone)
    touch(&dir, &day_file(2026, 11, 14));
    *wall.now.lock().unwrap() = dt(2026, 12, 15, 0, 1);
    a.record(Ev::TaskStart, 3, 0, 0, 0);
    let (d1, d2) = (dir.clone(), dir.clone());
    wait("the day-change prune ran", || !d1.join(day_file(2026, 10, 1)).exists() && !d2.join(day_file(2026, 11, 14)).exists());
    std::thread::sleep(std::time::Duration::from_millis(30));
    assert!(dir.join(day_file(2026, 11, 15)).exists(), "exactly 30 days old stays");
    assert!(dir.join(day_file(2026, 12, 15)).exists(), "the new day's own file was written");
}

// ---------- G4 ----------
#[test]
fn g4_clear_deletes_activity_files_truncates_the_app_log_and_deletes_rotated_logs() {
    let tmp = tempfile::tempdir().unwrap();
    let (act, logs) = (tmp.path().join("activity"), tmp.path().join("logs"));
    touch(&act, &day_file(2026, 11, 14));
    touch(&act, &day_file(2026, 11, 15));
    fs::create_dir_all(&logs).unwrap();
    fs::write(logs.join("smooth-operator.log"), "line one\nline two\n").unwrap();
    fs::write(logs.join("smooth-operator_2026-11-14_09-00-00.log"), "old").unwrap();
    fs::write(logs.join("smooth-operator_2026-11-13_09-00-00.log"), "older").unwrap();
    fs::write(logs.join("other.txt"), "keep").unwrap();
    clear(&act, &logs).unwrap();
    assert!(files(&act).iter().all(|n| !n.starts_with("activity-")), "{:?}", files(&act));
    assert_eq!(fs::metadata(logs.join("smooth-operator.log")).unwrap().len(), 0, "the live app log is truncated, not deleted");
    assert_eq!(files(&logs), vec!["other.txt".to_string(), "smooth-operator.log".to_string()], "rotated logs are gone, other files stay");
}

#[test]
fn g4_clear_with_nothing_there_is_fine_and_the_log_keeps_working_afterwards() {
    let tmp = tempfile::tempdir().unwrap();
    let (act, logs) = (tmp.path().join("activity"), tmp.path().join("logs"));
    fs::create_dir_all(&logs).unwrap();
    assert!(clear(&act, &logs).is_ok());
    let a = FileActivity::new(act.clone(), wall_at(2026, 11, 15));
    a.record(Ev::TaskStart, 1, 0, 0, 0);
    clear(&act, &logs).unwrap();
    a.record(Ev::TaskStart, 2, 0, 0, 0);
    assert_eq!(lines_of(&act.join(day_file(2026, 11, 15))).len(), 1, "the file is re-created after a clear");
}

#[test]
fn t2_the_menu_id_and_text_are_the_plan_strings() {
    assert_eq!(CLEAR_MENU_ID, "so_clear_activity");
    assert_eq!(CLEAR_MENU_TEXT, "Clear activity log");
}

// ---------- G5 ----------
#[test]
fn g5_only_digits_ever_reach_a_file() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("activity");
    let a = FileActivity::new(dir.clone(), wall_at(2026, 11, 15));
    for ev in [Ev::TaskStart, Ev::Step, Ev::Parked, Ev::Approved, Ev::Skipped, Ev::Expired, Ev::Replaced, Ev::Stopped, Ev::Blocked, Ev::Denied] {
        a.record(ev, u32::MAX, 7, 11, 71);
    }
    for f in files(&dir) {
        let body = fs::read_to_string(dir.join(&f)).unwrap();
        for l in body.lines() {
            let stripped: String = l.replace("\"ts\":", "").replace("\"ev\":", "").replace("\"task\":", "").replace("\"act\":", "").replace("\"op\":", "").replace("\"res\":", "");
            assert!(stripped.chars().all(|c| c.is_ascii_digit() || c == '{' || c == '}' || c == ','), "text in the activity file: {l}");
        }
    }
}

// ---------- G6 ----------
#[test]
fn g6_a_write_error_never_stops_the_task() {
    let tmp = tempfile::tempdir().unwrap();
    // the "directory" is a file: nothing can be created under it
    let blocker = tmp.path().join("blocker");
    fs::write(&blocker, "x").unwrap();
    let a = FileActivity::new(blocker.join("activity"), wall_at(2026, 11, 15));
    a.record(Ev::TaskStart, 1, 0, 0, 0); // must neither panic nor block
    a.record(Ev::Stopped, 1, 0, 0, 47);
    // the plain path still works afterwards for a good directory
    let good = FileActivity::new(tmp.path().join("ok"), wall_at(2026, 11, 15));
    good.record(Ev::TaskStart, 2, 0, 0, 0);
    assert_eq!(lines_of(&tmp.path().join("ok").join(day_file(2026, 11, 15))).len(), 1);
}
