// SPDX-License-Identifier: FSL-1.1-MIT
//! The executor. Runs a plan's ops (open/switch app, media key, YouTube play, Docs draft/open/paste,
//! Calendar save) behind the risk gate: an op that needs the user's OK parks the task until an approval.
//! Plans: draft/step-6-plan.md, draft/step-7a-plan.md.

pub mod executor;
pub mod metrics;
pub mod ops;
pub mod paste;
#[cfg(target_os = "macos")]
pub mod real;
pub mod test_browser;

use crate::so::brain::draft::DraftError;
use crate::so::brain::plan::OpKind;
use crate::so::link::protocol::ResultCode;
use crate::so::link::PORT_BUSY_TEXT;
use paste::PasteError;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

static RUNNING: OnceLock<Arc<executor::Executor>> = OnceLock::new();

/// Keeps the one executor reachable for `stop_running` (the app has exactly one).
#[cfg(target_os = "macos")]
fn register(ex: Arc<executor::Executor>) {
    let _ = RUNNING.set(ex);
}

/// Ends the running task, if any: called when the app quits (tray Quit leads here through the exit event).
pub fn stop_running() {
    if let Some(ex) = RUNNING.get() {
        ex.stop();
    }
}

/// Every limit in one place so tests can use short ones.
pub struct ExecConfig {
    pub link_wait: Duration,
    pub connecting_after: Duration,
    pub poll: Duration,
    pub retry_pause: Duration,
    pub max_retries: u8,
    pub yt_wait: Duration,
    pub page_wait: Duration,
    pub task_deadline: Duration,
    /// 7a: the AI draft call, the read-only `docs_check`, and `cal_save` (extension worst case 15 s + 12 s + slack).
    pub draft_wait: Duration,
    pub docs_check_wait: Duration,
    pub cal_wait: Duration,
}

/// yt/page waits are provisional (spike Z7 set them).
pub const EXEC: ExecConfig = ExecConfig {
    link_wait: Duration::from_secs(35),
    connecting_after: Duration::from_secs(1),
    poll: Duration::from_millis(200),
    retry_pause: Duration::from_secs(1),
    max_retries: 3,
    yt_wait: Duration::from_secs(40),
    page_wait: Duration::from_secs(20),
    task_deadline: Duration::from_secs(90),
    draft_wait: Duration::from_secs(40),
    docs_check_wait: Duration::from_secs(5),
    cal_wait: Duration::from_secs(32),
};

/// The ops that exist (an op outside this list is "Not available yet"). Each still passes `gate(op_risk(..))`
/// first: an op that needs the user's OK runs only after an approval.
pub const RUNS_NOW: &[OpKind] = &[
    OpKind::AppOpen,
    OpKind::AppSwitch,
    OpKind::MediaKey,
    OpKind::YoutubePlay,
    OpKind::DocsDraft,
    OpKind::DocsOpen,
    OpKind::DocsPaste,
    OpKind::CalendarSave,
];
pub const RESULT_SECS: u64 = 10;
pub const MAX_DAYS_AHEAD: i64 = 400;

/// Outcome of one op.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Res {
    Done,
    Ext(ResultCode),
    ChromeMissing,
    NotPaired,
    NotConnected,
    PortBusy,
    KeychainError,
    LinkTimeout,
    Lost,
    BadResult,
    TooLong,
    PastTime,
    NoSuchTime,
    TooFar,
    AppNotFound,
    AppAmbiguous,
    Failed,
    NotYet,
    Refused,
    Stopped,
    Deadline,
    /// 7a: the AI draft failed.
    Draft(DraftError),
    /// 7a: the paste failed or was not done.
    Paste(PasteError),
    /// The user skipped an approval.
    Skipped,
    /// The task is parked, waiting for the user's OK.
    Awaiting,
}

impl Res {
    /// Fixed integer for the log (never changes meaning once shipped).
    pub fn code(&self) -> u8 {
        use ResultCode as R;
        match self {
            Res::Done => 1,
            Res::Ext(c) => match c {
                R::Playing => 10,
                R::Ad => 11,
                R::Paused => 12,
                R::NoVideo => 13,
                R::EditorOpen => 14,
                R::NeedsLogin => 15,
                R::Consent => 16,
                R::NoAccess => 17,
                R::Timeout => 18,
                R::BadCmd => 19,
                R::Busy => 20,
                R::Unsafe => 21,
                R::Cancelled => 22,
                R::Error => 23,
                R::Saved => 24,
                R::NotFront => 25,
            },
            Res::ChromeMissing => 30,
            Res::NotPaired => 31,
            Res::NotConnected => 32,
            Res::PortBusy => 33,
            Res::KeychainError => 34,
            Res::LinkTimeout => 35,
            Res::Lost => 36,
            Res::BadResult => 37,
            Res::TooLong => 38,
            Res::PastTime => 39,
            Res::NoSuchTime => 40,
            Res::TooFar => 41,
            Res::AppNotFound => 42,
            Res::AppAmbiguous => 43,
            Res::Failed => 44,
            Res::NotYet => 45,
            Res::Refused => 46,
            Res::Stopped => 47,
            Res::Deadline => 48,
            Res::Draft(e) => 50 + *e as u8,
            Res::Paste(e) => 60 + *e as u8,
            Res::Skipped => 70,
            Res::Awaiting => 71,
        }
    }
    /// True: Done, Ext(Playing | Ad | Paused | EditorOpen | Saved), Awaiting.
    pub fn ok(&self) -> bool {
        matches!(self, Res::Done | Res::Ext(ResultCode::Playing | ResultCode::Ad | ResultCode::Paused | ResultCode::EditorOpen | ResultCode::Saved) | Res::Awaiting)
    }
}

/// One step's result: the op it ended on and how that went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepResult {
    pub op: OpKind,
    pub res: Res,
}

pub const PAIR_TEXT: &str = "Fix connection: pair the extension in Settings → General → Chrome extension";
pub const NOT_CONNECTED_TEXT: &str = "Fix connection: open Chrome and check the Smooth Operator extension is on";
pub const CONNECTING_TEXT: &str = "Connecting to Chrome…";
pub const BUSY_TEXT: &str = "Still working on the last task";
const KEYCHAIN_TEXT: &str = "Can't read the Chrome link key from the Keychain. Unlock your Mac and try again.";
const DOC_OPENED_TEXT: &str = "Google Doc opened";
const PASTED_TEXT: &str = "Pasted into the new Doc: check it in Chrome";
pub(crate) const STOPPED_TEXT: &str = "Stopped";
const DOC_LEFT_TEXT: &str = "Stopped: a blank Google Doc was left open";
pub(crate) const DOC_MAYBE_LEFT_TEXT: &str = "Stopped: a blank Google Doc may have been left open";
const CAL_SAVED_TEXT: &str = "Event saved in Google Calendar";
const CAL_INVITED_TEXT: &str = "Event saved; invitations sent";
pub(crate) const CAL_STOPPED_TEXT: &str = "Stopped: the event may have been saved";
pub(crate) const CAL_STOPPED_INVITED_TEXT: &str = "Stopped: the event may have been saved and invitations sent";
pub(crate) const CAL_SLOW_TEXT: &str = "Took too long: the event may have been saved";
const AWAITING_TEXT: &str = "Waiting for your OK";
const SKIPPED_TEXT: &str = "Skipped";
const LOGIN_TEXT: &str = "Google needs you in Chrome (sign-in or consent): finish it, then try again";
const NO_ACCESS_TEXT: &str =
    "Allow the Smooth Operator extension on YouTube and Google sites: chrome://extensions → Details → Site access";
pub(crate) const TOO_MANY_GUESTS_TEXT: &str = "Too many guests: 10 at most";
const FAILED_TEXT: &str = "That step failed: try again";

fn draft_text(e: DraftError) -> &'static str {
    match e {
        DraftError::NoKey => "AI not set up: Settings → General → AI",
        DraftError::Keychain => "Allow Keychain access in the dialog, then try again",
        DraftError::Offline => "No internet: the AI can't be reached",
        DraftError::Timeout => "The AI took too long: try again",
        DraftError::KeyInvalid => "The AI rejected the key: check Settings → General → AI",
        DraftError::Busy => "Still thinking about the last one",
        DraftError::Limit => "AI limit for this hour reached",
        DraftError::BadReply => "The AI's reply wasn't usable: try again",
        DraftError::Failed => "Couldn't write the text: try again",
    }
}

fn paste_text(e: PasteError) -> &'static str {
    match e {
        PasteError::NotChrome => "Chrome wasn't in front: nothing pasted",
        PasteError::NotFront => "The new Doc wasn't in front: nothing pasted",
        PasteError::ClipboardTooBig => "Your clipboard is too big to save safely: nothing pasted",
        PasteError::Clipboard => "Clipboard changed: nothing pasted",
        // Interim (7a): the real paster arrives in increment 4, which brings back the Accessibility hint.
        PasteError::Keys => "Not available yet",
        PasteError::Stopped => STOPPED_TEXT,
    }
}

/// The fixed panel text for a step result. Never contains a URL, page text or extension string.
/// (App names, the "Not available yet" step line and the Calendar "may have been saved" texts are added by the
/// executor, which knows the action and whether a Save was sent.)
pub fn result_text(s: &StepResult, guests_named: bool) -> String {
    use ResultCode as R;
    let t = match s.res {
        Res::Done if s.op == OpKind::DocsPaste => PASTED_TEXT,
        Res::Done => "Done",
        Res::Ext(R::Playing) => "Playing on YouTube",
        Res::Ext(R::Ad) => "An ad is playing; your video starts after it",
        Res::Ext(R::Paused) => "Video opened but paused: press play in Chrome",
        Res::Ext(R::NoVideo) => "No playable video found for that search",
        Res::Ext(R::EditorOpen) => DOC_OPENED_TEXT,
        Res::Ext(R::Saved) => {
            if guests_named {
                CAL_INVITED_TEXT
            } else {
                CAL_SAVED_TEXT
            }
        }
        Res::Ext(R::NeedsLogin | R::Consent) => LOGIN_TEXT,
        Res::Ext(R::NoAccess) => NO_ACCESS_TEXT,
        Res::Ext(R::Timeout) => "Chrome didn't finish loading: try again",
        Res::NotYet => "Not available yet",
        Res::Refused => "Blocked: handed back to you",
        Res::ChromeMissing => "Google Chrome not found: install it for web tasks",
        Res::NotPaired => PAIR_TEXT,
        Res::NotConnected => NOT_CONNECTED_TEXT,
        Res::PortBusy => PORT_BUSY_TEXT,
        Res::KeychainError => KEYCHAIN_TEXT,
        Res::PastTime => "That time has already passed",
        Res::NoSuchTime => "That time doesn't exist (clock change)",
        Res::TooFar => "That date is too far ahead",
        Res::AppNotFound => "I couldn't find that app",
        Res::AppAmbiguous => "More than one app matches: say the full name",
        Res::Stopped => match s.op {
            OpKind::DocsPaste => DOC_LEFT_TEXT,
            _ => STOPPED_TEXT,
        },
        Res::Deadline => "Took too long: stopped",
        Res::Draft(e) => draft_text(e),
        Res::Paste(e) => paste_text(e),
        Res::Skipped => SKIPPED_TEXT,
        Res::Awaiting => AWAITING_TEXT,
        Res::Ext(R::BadCmd | R::Busy | R::Unsafe | R::Cancelled | R::Error | R::NotFront)
        | Res::LinkTimeout
        | Res::Lost
        | Res::BadResult
        | Res::TooLong
        | Res::Failed => FAILED_TEXT,
    };
    t.to_string()
}
