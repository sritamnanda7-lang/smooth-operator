// SPDX-License-Identifier: FSL-1.1-MIT
//! Debug-only browser identity for the test rig. Plan: draft/rig-plan.md R2.
//!
//! In a debug build, `SO_TEST_BROWSER=<abs path to .app>` will swap "Google
//! Chrome" for a test browser; a release build always uses real Chrome. `resolve` is pure (the bundle-ID
//! lookup is passed in) so tests need no real app.

use std::path::{Path, PathBuf};

#[cfg_attr(not(debug_assertions), allow(unused))]
pub const ENV_FLAG: &str = "SO_TEST_BROWSER";
#[cfg_attr(not(debug_assertions), allow(unused))]
pub const ALLOWED_BUNDLE_IDS: &[&str] = &["com.sritamnanda.smoothoperator.testbrowser", "com.google.chrome.for.testing"];
/// True only in debug builds (`cfg!` is a compile-time yes/no).
#[cfg_attr(not(debug_assertions), allow(unused))]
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

/// "No browser": a rejected override. Empty bundle ID and no path, so it is never real Chrome.
#[cfg_attr(not(debug_assertions), allow(unused))]
pub fn blocked() -> BrowserId {
    BrowserId { name: String::new(), bundle_id: String::new(), path: None }
}

impl BrowserId {
    /// True for `blocked()`: the executor must open nothing.
    #[cfg_attr(not(all(target_os = "macos", debug_assertions)), allow(unused))]
    pub fn is_blocked(&self) -> bool {
        self.bundle_id.is_empty()
    }
}

/// The browser to use. Debug builds only: `env_value` (the `SO_TEST_BROWSER` text, read by the caller)
/// must be an absolute path to a `.app` folder whose bundle ID (from `bundle_id_of`) is in
/// `ALLOWED_BUNDLE_IDS`. No value or a blank one gives real Chrome; any other value that fails
/// these checks gives `blocked()` (fail closed). Every release build gives real Chrome.
#[cfg_attr(not(debug_assertions), allow(unused))]
pub fn resolve(env_value: Option<&str>, bundle_id_of: &dyn Fn(&Path) -> Option<String>) -> BrowserId {
    let text = env_value.map(str::trim).unwrap_or_default();
    if !COMPILED || text.is_empty() {
        return real_chrome();
    }
    let path = PathBuf::from(text);
    let name = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".app")).filter(|n| !n.is_empty());
    let Some(name) = name.filter(|_| path.is_absolute()) else { return blocked() };
    match bundle_id_of(&path) {
        Some(id) if ALLOWED_BUNDLE_IDS.contains(&id.as_str()) => BrowserId { name: name.to_string(), bundle_id: id, path: Some(path) },
        _ => blocked(),
    }
}

/// The names that mean "Chrome" to a speaker: "chrome" or "google chrome", any case. Nothing else.
pub fn is_chrome_name(name: &str) -> bool {
    name.eq_ignore_ascii_case("chrome") || name.eq_ignore_ascii_case("google chrome")
}
