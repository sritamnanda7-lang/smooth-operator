// SPDX-License-Identifier: FSL-1.1-MIT
//! macOS effects for the executor: the real link, Chrome via `OpenLauncher`, the local zone, and the
//! one place the `Executor` is built (called from `stt::setup`).

use super::executor::{Browser, ChromeFront, Effects, Executor, FrontError};
use super::ops::WallClock;
use super::paste::{FrontApp, KeyPoster, MacPaster};
use super::test_browser::{self, BrowserId};
use super::{register, EXEC};
use crate::input::EnigoState;
use crate::so::brain::draft::Writer;
use crate::so::hotkey::SystemClock;
use crate::so::link::commands::LinkState;
use crate::so::link::protocol::Command;
use crate::so::link::server::{CmdReply, Link, LinkError};
use crate::so::rules::apps::{AppCatalog, AppEntry};
use crate::so::rules::hands::AppLauncher;
use crate::so::rules::real::{EnigoMediaKeys, OpenLauncher, SystemCatalog};
use crate::so::safety::activity::{Activity, Ev};
use crate::so::safety::approval::{Desk, SwallowSet, APPROVAL};
use chrono::{DateTime, Local, LocalResult, NaiveDateTime, TimeZone, Utc};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;
use objc2_app_kit::NSWorkspace;
use tauri::{AppHandle, Manager};

/// The real link: both calls go straight to `Link` (`request` blocks, so the executor runs on a plain thread).
pub struct LinkBrowser(pub Arc<Link>);

impl Browser for LinkBrowser {
    fn link_state(&self) -> LinkState {
        self.0.settle_token_state();
        self.0.state()
    }
    fn request(&self, cmd: &Command, wait: Duration, stop: &AtomicBool) -> Result<CmdReply, LinkError> {
        self.0.request(cmd, wait, stop)
    }
}

const CFT_BUNDLE_ID: &str = "com.google.chrome.for.testing";

/// Finds the browser (`BrowserId`, normally "Google Chrome") and opens it with `OpenLauncher` (starts it,
/// or fronts it). A test browser (debug builds only) has a path: that exact `.app` is opened, and
/// `/usr/bin/open` fronts it if it is already running.
pub struct ChromeOpener {
    pub browser: BrowserId,
}

impl ChromeFront for ChromeOpener {
    fn front(&self) -> Result<(), FrontError> {
        if self.browser.is_blocked() {
            return Err(FrontError::NotInstalled);
        }
        if let Some(path) = &self.browser.path {
            // Test browser (wrapper or CfT) already running: front CfT by its constant bundle ID, never relaunch.
            if OpenLauncher::is_running(CFT_BUNDLE_ID) {
                return OpenLauncher.open_bundle(CFT_BUNDLE_ID).map_err(|_| FrontError::Failed);
            }
            return OpenLauncher.open(path).map_err(|_| FrontError::Failed);
        }
        let chrome = SystemCatalog.list().into_iter().find(|a| a.name.eq_ignore_ascii_case("Google Chrome"));
        let Some(chrome) = chrome else { return Err(FrontError::NotInstalled) };
        OpenLauncher.open(&chrome.path).map_err(|_| FrontError::Failed)
    }
}

/// The installed-app list, with real Chrome swapped for the test browser when one is active: names that
/// mean "Chrome" (`is_chrome_name`) then open the test browser, in the fast rules and for brain steps
/// alike. With real Chrome (always, in release builds) the list is the system list, unchanged.
pub struct BrowserCatalog {
    inner: SystemCatalog,
    browser: BrowserId,
}

impl AppCatalog for BrowserCatalog {
    fn list(&self) -> Vec<AppEntry> {
        let mut apps = self.inner.list();
        if self.browser.is_blocked() {
            // Fail closed: a rejected override leaves no Chrome at all (not even the real one).
            apps.retain(|a| !test_browser::is_chrome_name(&a.name));
        } else if let Some(path) = &self.browser.path {
            apps.retain(|a| !test_browser::is_chrome_name(&a.name));
            apps.push(AppEntry { name: "Google Chrome".to_string(), path: path.clone(), running: false });
        }
        apps
    }
}

pub fn catalog(browser: &BrowserId) -> Arc<dyn AppCatalog> {
    Arc::new(BrowserCatalog { inner: SystemCatalog, browser: browser.clone() })
}

/// The Mac's own time zone, DST included (chrono reads it from the system).
pub struct LocalWall;

impl WallClock for LocalWall {
    fn now_local(&self) -> NaiveDateTime {
        Local::now().naive_local()
    }
    fn to_utc(&self, local: NaiveDateTime) -> LocalResult<DateTime<Utc>> {
        Local.from_local_datetime(&local).map(|d| d.with_timezone(&Utc))
    }
}

/// Cmd+V through Handy's `input::send_paste_ctrl_v` and the shared `EnigoState`. Enigo (the keyboard-event
/// library) must run on the app's main thread on macOS, so the keys are sent there and we wait for the result
/// (the same pattern as `EnigoMediaKeys`). A request that timed out before it started is cancelled; one that
/// already started is waited for, so Cmd+V never fires after the panel said the paste failed.
pub struct EnigoPaste {
    app: AppHandle,
}

/// Handy's own modifier hold for the paste chord.
const PASTE_HOLD_MS: u64 = 100;
const PASTE_KEYS_WAIT: Duration = Duration::from_secs(2);
const KEYS_PENDING: u8 = 0;
const KEYS_STARTED: u8 = 1;
const KEYS_CANCELLED: u8 = 2;

impl KeyPoster for EnigoPaste {
    fn cmd_v(&self) -> Result<(), ()> {
        if self.app.try_state::<EnigoState>().is_none() {
            crate::commands::initialize_enigo(self.app.clone()).map_err(|_| ())?;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let app = self.app.clone();
        // One shared state, moved only by compare_exchange: Pending -> Started (the main thread, before it
        // touches the keys) or Pending -> Cancelled (us, on timeout). Exactly one of them wins.
        let state = Arc::new(AtomicU8::new(KEYS_PENDING));
        let theirs = state.clone();
        self.app
            .run_on_main_thread(move || {
                let result = (|| {
                    if theirs.compare_exchange(KEYS_PENDING, KEYS_STARTED, Ordering::SeqCst, Ordering::SeqCst).is_err() {
                        return Err(());
                    }
                    let enigo_state = app.try_state::<EnigoState>().ok_or(())?;
                    let mut enigo = enigo_state.0.lock().map_err(|_| ())?;
                    crate::input::send_paste_ctrl_v(&mut enigo, PASTE_HOLD_MS).map_err(|_| ())
                })();
                let _ = tx.send(result);
            })
            .map_err(|_| ())?;
        // The chord holds the modifier for PASTE_HOLD_MS on the main thread: allow for that.
        match rx.recv_timeout(PASTE_KEYS_WAIT) {
            Ok(result) => result,
            Err(_) => {
                if state.compare_exchange(KEYS_PENDING, KEYS_CANCELLED, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                    Err(()) // the keys never started and now never will
                } else {
                    // The chord already started: its result is the truth (a V may have reached Chrome).
                    rx.recv().unwrap_or(Err(()))
                }
            }
        }
    }
}

/// True when the frontmost app (asked of `NSWorkspace`) is the browser: its bundle ID is one of `accept`. A
/// blocked browser has an empty ID and never matches.
pub struct ChromeFrontApp {
    accept: Vec<String>,
}

impl ChromeFrontApp {
    pub fn new(browser: &BrowserId) -> Self {
        let mut accept = vec![browser.bundle_id.clone()];
        // A test browser runs as Chrome for Testing (see `ChromeOpener`).
        if browser.path.is_some() {
            accept.push(CFT_BUNDLE_ID.to_string());
        }
        accept.retain(|id| !id.is_empty());
        ChromeFrontApp { accept }
    }
}

impl FrontApp for ChromeFrontApp {
    fn is_chrome(&self) -> bool {
        NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .and_then(|a| a.bundleIdentifier())
            .is_some_and(|b| self.accept.iter().any(|id| *id == b.to_string()))
    }
}

/// Still inert in 7a increment 4: the activity log and the swallow set arrive with increment 6 (the desk then
/// also gets its real `busy`). They fail closed: an approval parks and simply expires.
struct Inert;

impl Activity for Inert {
    fn record(&self, _ev: Ev, _task: u32, _act: u8, _op: u8, _res: u8) {}
}
impl SwallowSet for Inert {
    fn fill(&self) {}
    fn empty(&self) {}
}

/// Builds the one executor with the real effects and registers it so quitting can stop its task.
/// `None` if the link was not set up (the app then keeps step 4's behaviour).
pub fn build(app: &AppHandle, browser: BrowserId, writer: Arc<dyn Writer>) -> Option<Arc<Executor>> {
    let link = app.try_state::<Arc<Link>>()?.inner().clone();
    let apps = catalog(&browser);
    let clock = Arc::new(SystemClock);
    let desk = Desk::new(APPROVAL, clock.clone(), Arc::new(Inert), Arc::new(Inert), Arc::new(|| false));
    let front = Arc::new(ChromeFrontApp::new(&browser));
    let paster = Arc::new(MacPaster {
        board: None,
        keys: Arc::new(EnigoPaste { app: app.clone() }),
        sleep: Arc::new(std::thread::sleep),
    });
    let fx = Effects {
        browser: Arc::new(LinkBrowser(link)),
        chrome: Arc::new(ChromeOpener { browser }),
        media: Arc::new(EnigoMediaKeys::new(app.clone())),
        apps,
        launcher: Arc::new(OpenLauncher),
        wall: Arc::new(LocalWall),
        clock,
        sleep: Arc::new(std::thread::sleep),
        writer,
        paster,
        front,
        log: Arc::new(Inert),
        desk,
    };
    let ex = Executor::new(fx, EXEC);
    register(ex.clone());
    Some(ex)
}
