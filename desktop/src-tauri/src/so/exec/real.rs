// SPDX-License-Identifier: FSL-1.1-MIT
//! macOS effects for the executor: the real link, Chrome via `OpenLauncher`, the local zone, and the
//! one place the `Executor` is built (called from `stt::setup`).

use super::executor::{Browser, ChromeFront, Effects, Executor, FrontError};
use super::ops::WallClock;
use super::paste::{FrontApp, PasteError, Paster};
use super::test_browser::{self, BrowserId};
use super::{register, EXEC};
use crate::so::brain::draft::{DraftError, Writer};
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
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;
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

/// 7a stub effects: do nothing, fail closed. Replaced by the real writer, paster, front-app check, activity
/// log and swallow set when the 7a increments wire them (increment 6).
struct Inert;

impl Writer for Inert {
    fn draft(&self, _topic: &str, _words: u16) -> Result<String, DraftError> {
        Err(DraftError::Failed)
    }
}
impl Paster for Inert {
    fn paste(&self, _text: &str, _ready: &dyn Fn() -> Result<(), PasteError>, _stop: &AtomicBool) -> Result<(), PasteError> {
        Err(PasteError::Keys)
    }
}
impl FrontApp for Inert {
    fn is_chrome(&self) -> bool {
        false
    }
}
impl Activity for Inert {
    fn record(&self, _ev: Ev, _task: u32, _act: u8, _op: u8, _res: u8) {}
}
impl SwallowSet for Inert {
    fn fill(&self) {}
    fn empty(&self) {}
}

/// Builds the one executor with the real effects and registers it so quitting can stop its task.
/// `None` if the link was not set up (the app then keeps step 4's behaviour).
pub fn build(app: &AppHandle, browser: BrowserId) -> Option<Arc<Executor>> {
    let link = app.try_state::<Arc<Link>>()?.inner().clone();
    let apps = catalog(&browser);
    let clock = Arc::new(SystemClock);
    let desk = Desk::new(APPROVAL, clock.clone(), Arc::new(Inert), Arc::new(Inert), Arc::new(|| false));
    let fx = Effects {
        browser: Arc::new(LinkBrowser(link)),
        chrome: Arc::new(ChromeOpener { browser }),
        media: Arc::new(EnigoMediaKeys::new(app.clone())),
        apps,
        launcher: Arc::new(OpenLauncher),
        wall: Arc::new(LocalWall),
        clock,
        sleep: Arc::new(std::thread::sleep),
        writer: Arc::new(Inert),
        paster: Arc::new(Inert),
        front: Arc::new(Inert),
        log: Arc::new(Inert),
        desk,
    };
    let ex = Executor::new(fx, EXEC);
    register(ex.clone());
    Some(ex)
}
