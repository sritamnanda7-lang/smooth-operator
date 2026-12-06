// SPDX-License-Identifier: FSL-1.1-MIT
//! Debug-only browser identity for the test rig. Plan: draft/rig-plan.md R2.
//!
//! STUB: signatures only. In a debug build, `SO_TEST_BROWSER=<abs path to .app>` will swap "Google
//! Chrome" for a test browser; a release build always uses real Chrome. `resolve` is pure (the bundle-ID
//! lookup is passed in) so tests need no real app.

use std::path::{Path, PathBuf};

pub const ENV_FLAG: &str = "SO_TEST_BROWSER";
pub const ALLOWED_BUNDLE_IDS: &[&str] = &["com.sritamnanda.smoothoperator.testbrowser", "com.google.chrome.for.testing"];
/// True only in debug builds (`cfg!` is a compile-time yes/no).
pub const COMPILED: bool = cfg!(debug_assertions);

/// Which browser the executor opens and fronts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserId {
    pub name: String,
    pub bundle_id: String,
    pub path: Option<PathBuf>,
}

/// Google Chrome as installed normally (found by name, so no path).
pub fn real_chrome() -> BrowserId {
    BrowserId { name: "Google Chrome".to_string(), bundle_id: "com.google.Chrome".to_string(), path: None }
}

/// STUB (compile-only default, not the logic): always real Chrome.
pub fn resolve(_env_value: Option<&str>, _bundle_id_of: &dyn Fn(&Path) -> Option<String>) -> BrowserId {
    real_chrome()
}

/// STUB (compile-only default, not the logic): always false.
pub fn is_chrome_name(_name: &str) -> bool {
    false
}
