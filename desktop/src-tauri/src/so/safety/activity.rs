// SPDX-License-Identifier: FSL-1.1-MIT
//! The activity log: integers and fixed codes only, one JSON line per event, 30 days, cleared from the tray.
//! 7a stub: bodies are `todo!()`.

#![allow(dead_code)] // 7a stub: wired in later increments; remove when implemented

use crate::so::exec::ops::WallClock;
use chrono::NaiveDate;
use std::path::{Path, PathBuf};
use std::sync::Arc;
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

/// Writes `<dir>/activity-YYYY-MM-DD.jsonl`.
pub struct FileActivity;

impl FileActivity {
    pub fn new(_dir: PathBuf, _wall: Arc<dyn WallClock>) -> Self {
        FileActivity
    }
}

impl Activity for FileActivity {
    fn record(&self, _ev: Ev, _task: u32, _act: u8, _op: u8, _res: u8) {
        todo!("7a stub")
    }
}

pub const KEEP_DAYS: i64 = 30;

/// Deletes activity files older than `KEEP_DAYS` days before `today`; returns how many.
pub fn prune(_dir: &Path, _today: NaiveDate) -> std::io::Result<usize> {
    todo!("7a stub")
}

/// Deletes the activity files, truncates the app log, deletes rotated `smooth-operator*.log`.
pub fn clear(_activity_dir: &Path, _app_log_dir: &Path) -> std::io::Result<()> {
    todo!("7a stub")
}

pub const CLEAR_MENU_ID: &str = "so_clear_activity";
pub const CLEAR_MENU_TEXT: &str = "Clear activity log";

/// The tray item (tray.rs puts it above Quit, in both layouts).
pub fn clear_menu_item(_app: &AppHandle) -> tauri::Result<MenuItem<tauri::Wry>> {
    todo!("7a stub")
}

/// `app.on_menu_event` handler: our id clears the log and shows the text; other ids are ignored.
pub fn on_menu(_app: &AppHandle, _id: &str) {
    todo!("7a stub")
}
