// SPDX-License-Identifier: FSL-1.1-MIT
//! The activity log: integers and fixed codes only, one JSON line per event, 30 days, cleared from the tray.
//! Plan: draft/step-7a-plan.md (l), (m), FQ7. A write error never stops a task.

use crate::so::exec::ops::WallClock;
use super::ControlsUi;
use crate::so::panel::{next_owner, panel_out, Kind, Line, PanelPayload};
use chrono::{LocalResult, NaiveDate};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use tauri::menu::MenuItem;
use tauri::AppHandle;

/// Event codes (never change meaning once shipped).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ev {
    TaskStart = 1,
    Step = 2,
    Parked = 3,
    Approved = 4,
    Skipped = 5,
    Expired = 6,
    Replaced = 7,
    Stopped = 8,
    Blocked = 9,
    Denied = 11,
}

pub trait Activity: Send + Sync {
    fn record(&self, ev: Ev, task: u32, act: u8, op: u8, res: u8);
}

const PREFIX: &str = "activity-";
const SUFFIX: &str = ".jsonl";

fn file_name(day: NaiveDate) -> String {
    format!("{PREFIX}{}{SUFFIX}", day.format("%Y-%m-%d"))
}

/// The day an activity file is for, from its name; `None` for any other file.
fn day_of(name: &str) -> Option<NaiveDate> {
    let date = name.strip_prefix(PREFIX)?.strip_suffix(SUFFIX)?;
    NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()
}

/// Writes `<dir>/activity-YYYY-MM-DD.jsonl` (directory 0700, files 0600 on Mac).
/// Line: `{"ts":<unix s>,"ev":n,"task":n,"act":n,"op":n,"res":n}`: numbers only, nothing the user said or saw.
pub struct FileActivity {
    dir: PathBuf,
    wall: Arc<dyn WallClock>,
    /// The day the last prune ran for; a different day starts a new prune. The lock also keeps lines whole.
    pruned_for: Mutex<NaiveDate>,
}

impl FileActivity {
    /// Starts a prune of old files (on its own short thread, never the caller's).
    pub fn new(dir: PathBuf, wall: Arc<dyn WallClock>) -> Self {
        let today = wall.now_local().date();
        let me = FileActivity { dir, wall, pruned_for: Mutex::new(today) };
        me.prune_in_background(today);
        me
    }

    fn prune_in_background(&self, today: NaiveDate) {
        let dir = self.dir.clone();
        // A failed spawn or prune only means old files stay a little longer.
        let _ = std::thread::Builder::new().name("so-prune".into()).spawn(move || {
            let _ = prune(&dir, today);
        });
    }

    fn ensure_dir(&self) -> std::io::Result<()> {
        if self.dir.is_dir() {
            return Ok(());
        }
        let mut b = fs::DirBuilder::new();
        b.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
        b.create(&self.dir)
    }

    fn append(&self, day: NaiveDate, line: &str) -> std::io::Result<()> {
        self.ensure_dir()?;
        let mut o = OpenOptions::new();
        o.create(true).append(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        o.open(self.dir.join(file_name(day)))?.write_all(line.as_bytes())
    }
}

impl Activity for FileActivity {
    fn record(&self, ev: Ev, task: u32, act: u8, op: u8, res: u8) {
        let local = self.wall.now_local();
        let day = local.date();
        let ts = match self.wall.to_utc(local) {
            LocalResult::Single(t) => t.timestamp(),
            LocalResult::Ambiguous(a, b) => a.min(b).timestamp(),
            LocalResult::None => local.and_utc().timestamp(),
        };
        let line = format!("{{\"ts\":{ts},\"ev\":{},\"task\":{task},\"act\":{act},\"op\":{op},\"res\":{res}}}\n", ev as u8);
        // One lock for the day check and the write: lines from many threads never mix.
        let mut pruned_for = self.pruned_for.lock().unwrap_or_else(|e| e.into_inner());
        if *pruned_for != day {
            *pruned_for = day;
            self.prune_in_background(day);
        }
        let _ = self.append(day, &line); // a write error never stops a task
    }
}

pub const KEEP_DAYS: i64 = 30;

/// Deletes activity files older than `KEEP_DAYS` days before `today`; returns how many. A missing folder is `Ok(0)`.
pub fn prune(dir: &Path, today: NaiveDate) -> std::io::Result<usize> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    let mut gone = 0;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(day) = name.to_str().and_then(day_of) else { continue };
        if (today - day).num_days() > KEEP_DAYS && fs::remove_file(entry.path()).is_ok() {
            gone += 1;
        }
    }
    Ok(gone)
}

const APP_LOG: &str = "smooth-operator.log";

/// Deletes the activity files, truncates the app log (it stays open for the logger), deletes rotated
/// `smooth-operator*.log`. Goes on after a failure and returns the first error.
pub fn clear(activity_dir: &Path, app_log_dir: &Path) -> std::io::Result<()> {
    let mut first: Option<std::io::Error> = None;
    let mut note = |r: std::io::Result<()>| {
        if let Err(e) = r {
            first.get_or_insert(e);
        }
    };
    if let Ok(entries) = fs::read_dir(activity_dir) {
        for entry in entries.flatten() {
            if entry.file_name().to_str().and_then(day_of).is_some() {
                note(fs::remove_file(entry.path()));
            }
        }
    }
    if let Ok(entries) = fs::read_dir(app_log_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if name == APP_LOG {
                // Append mode, then cut to 0: safe while the logger holds the file open.
                note(OpenOptions::new().append(true).open(entry.path()).and_then(|f| f.set_len(0)));
            } else if name.starts_with("smooth-operator") && name.ends_with(".log") {
                note(fs::remove_file(entry.path()));
            }
        }
    }
    first.map_or(Ok(()), Err)
}

pub const CLEAR_MENU_ID: &str = "so_clear_activity";
pub const CLEAR_MENU_TEXT: &str = "Clear activity log";
const CLEARED_TEXT: &str = "Activity log cleared";
const CLEAR_FAILED_TEXT: &str = "Couldn't clear all of the activity log";
const CLEARED_SECS: u64 = 3;

/// Where the activity files live: `<app data>/activity`.
pub fn activity_dir(app: &AppHandle) -> Option<PathBuf> {
    crate::portable::app_data_dir(app).ok().map(|d| d.join("activity"))
}

/// The tray item (tray.rs puts it above Quit, in both layouts).
pub fn clear_menu_item(app: &AppHandle) -> tauri::Result<MenuItem<tauri::Wry>> {
    MenuItem::with_id(app, CLEAR_MENU_ID, CLEAR_MENU_TEXT, true, None::<&str>)
}

/// The one activity log, under `<app data>/activity`. Building it starts the startup prune (once; a new day prunes again).
pub fn file_activity(app_data: &Path, wall: Arc<dyn WallClock>) -> Arc<FileActivity> {
    Arc::new(FileActivity::new(app_data.join("activity"), wall))
}

/// The menu handler without an `AppHandle`: our id runs `clear`, then says the result through `say`; returns true
/// when the id was ours (even if clearing failed). Other ids are not touched.
pub fn on_menu_with(id: &str, clear: &dyn Fn() -> bool, say: &dyn Fn(Line)) -> bool {
    if id != CLEAR_MENU_ID {
        return false;
    }
    let done = clear();
    say(Line::new(if done { CLEARED_TEXT } else { CLEAR_FAILED_TEXT }, if done { Kind::Info } else { Kind::Warn }));
    true
}

/// The tray's `say`: the text goes through the controls' `ControlsUi` (the sink's `TaggedPanel`) under a fresh owner,
/// and is hidden by that owner after `CLEARED_SECS`. So a pending review is told it was covered, and comes back when
/// the text hides (a plain write to the raw panel would leave the desk thinking the review is still up).
pub fn say_via(ui: Arc<dyn ControlsUi>) -> Box<dyn Fn(Line) + Send + Sync> {
    Box::new(move |line| {
        let owner = next_owner();
        ui.show_lines(owner, vec![line]);
        ui.hide_after(owner, CLEARED_SECS);
    })
}

/// Lives for the app's whole lifetime on purpose (no cycle: the UI never points back here).
/// The controls' panel side, set once when the approval controls are built (`stt::attach_controls`).
static TRAY_UI: OnceLock<Arc<dyn ControlsUi>> = OnceLock::new();

pub fn set_tray_ui(ui: Arc<dyn ControlsUi>) {
    let _ = TRAY_UI.set(ui);
}

/// `app.on_menu_event` handler: our id clears the log and shows the text; other ids are ignored.
pub fn on_menu(app: &AppHandle, id: &str) -> bool {
    let do_clear = || match (activity_dir(app), crate::portable::app_log_dir(app).ok()) {
        (Some(a), Some(l)) => clear(&a, &l).is_ok(),
        _ => false,
    };
    let say: Box<dyn Fn(Line) + Send + Sync> = match TRAY_UI.get() {
        Some(ui) => say_via(ui.clone()),
        // No approval controls (no speech, not macOS): nothing can be pending, the raw panel is fine.
        None => {
            let app = app.clone();
            Box::new(move |line| {
                crate::so::panel::show_timed(&panel_out(&app), PanelPayload::new(vec![line]), std::time::Duration::from_secs(CLEARED_SECS))
            })
        }
    };
    on_menu_with(id, &do_clear, &*say)
}

// `on_menu` and `clear_menu_item` are used by the app on macOS builds only (the tray); `file_activity` by `exec/real.rs`.
// These references keep them compiled on other platforms without a dead-code warning and without an allow.
const _: () = {
    let _ = file_activity;
    let _ = clear_menu_item;
    let _ = on_menu;
    let _ = set_tray_ui;
};
