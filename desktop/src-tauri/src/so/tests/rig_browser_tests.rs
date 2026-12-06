// SPDX-License-Identifier: FSL-1.1-MIT
//! Rig R2: debug-only test-browser identity (`so::exec::test_browser`). Numbers follow draft/rig-plan.md
//! (T2 here; T1, T3, T4 are in `tests/strip-checks/tests/rig_checks.rs` and `rules_release_tests.rs`).
//! Pure: the bundle-ID lookup is a closure, so no real app, plist or process is touched.
use crate::so::exec::test_browser::{is_chrome_name, real_chrome, resolve, ALLOWED_BUNDLE_IDS};
use std::path::Path;

const WRAPPER_ID: &str = "com.sritamnanda.smoothoperator.testbrowser";
const CFT_ID: &str = "com.google.chrome.for.testing";

/// A lookup that answers `id` for every path.
fn always(id: &'static str) -> impl Fn(&Path) -> Option<String> {
    move |_| Some(id.to_string())
}

#[test]
fn the_real_chrome_identity_is_google_chrome_found_by_name() {
    let c = real_chrome();
    assert_eq!(c.name, "Google Chrome");
    assert_eq!(c.bundle_id, "com.google.Chrome");
    assert_eq!(c.path, None);
}

#[test]
fn only_the_wrapper_and_chrome_for_testing_are_allowed() {
    assert_eq!(ALLOWED_BUNDLE_IDS, &[WRAPPER_ID, CFT_ID]);
    assert!(!ALLOWED_BUNDLE_IDS.contains(&"com.google.Chrome"), "real Chrome must never be an allowed override");
}

// ---- is_chrome_name (pure; same answer in every build) ----
#[test]
fn chrome_names_are_recognised_ignoring_case() {
    for n in ["chrome", "Chrome", "CHROME", "google chrome", "Google Chrome", "GOOGLE CHROME"] {
        assert!(is_chrome_name(n), "{n:?} must be a Chrome name");
    }
}

#[test]
fn other_names_are_not_chrome() {
    for n in ["chromium", "Chromium", "chrome remote desktop", "Chrome Remote Desktop", "", " ", "google", "chrome for testing", "Safari", "chromee"] {
        assert!(!is_chrome_name(n), "{n:?} must not be a Chrome name");
    }
}

// ---- resolve, debug builds: the override works, but only for the allowed apps ----
#[cfg(debug_assertions)]
mod debug_resolve {
    use super::*;
    use crate::so::exec::test_browser::BrowserId;
    use std::path::PathBuf;

    const APP: &str = "/Users/tester/so-rig/SO Test Browser.app";

    #[test]
    fn the_flag_is_compiled_in_for_debug_builds() {
        assert!(std::hint::black_box(crate::so::exec::test_browser::COMPILED));
    }

    #[test]
    fn no_value_or_an_empty_value_gives_real_chrome() {
        assert_eq!(resolve(None, &always(WRAPPER_ID)), real_chrome());
        assert_eq!(resolve(Some(""), &always(WRAPPER_ID)), real_chrome());
        assert_eq!(resolve(Some("   "), &always(WRAPPER_ID)), real_chrome());
    }

    #[test]
    fn each_allowed_bundle_id_gives_that_browser_with_its_path_and_the_app_name() {
        for id in ALLOWED_BUNDLE_IDS {
            let got = resolve(Some(APP), &|_| Some((*id).to_string()));
            assert_eq!(
                got,
                BrowserId { name: "SO Test Browser".into(), bundle_id: (*id).to_string(), path: Some(PathBuf::from(APP)) },
                "bundle id {id}"
            );
        }
    }

    #[test]
    fn the_name_is_the_app_folder_name_without_dot_app() {
        let got = resolve(Some("/Applications/Google Chrome for Testing.app"), &always(CFT_ID));
        assert_eq!(got.name, "Google Chrome for Testing");
        assert_eq!(got.bundle_id, CFT_ID);
        assert_eq!(got.path, Some(PathBuf::from("/Applications/Google Chrome for Testing.app")));
    }

    #[test]
    fn the_lookup_receives_the_path_that_was_given() {
        let seen = std::cell::RefCell::new(None);
        let _ = resolve(Some(APP), &|p| {
            *seen.borrow_mut() = Some(p.to_path_buf());
            Some(WRAPPER_ID.to_string())
        });
        assert_eq!(seen.into_inner(), Some(PathBuf::from(APP)));
    }

    #[test]
    fn a_relative_path_is_ignored() {
        for v in ["SO Test Browser.app", "./SO Test Browser.app", "so-rig/SO Test Browser.app", "~/so-rig/SO Test Browser.app"] {
            assert_eq!(resolve(Some(v), &always(WRAPPER_ID)), real_chrome(), "{v:?}");
        }
    }

    #[test]
    fn a_path_that_is_not_a_dot_app_is_ignored() {
        for v in ["/Users/tester/so-rig/browser", "/Users/tester/so-rig/SO Test Browser.app/Contents/MacOS/x", "/Users/tester/so-rig/x.dmg", "/", "/app", "/x/.app.txt"] {
            assert_eq!(resolve(Some(v), &always(WRAPPER_ID)), real_chrome(), "{v:?}");
        }
    }

    #[test]
    fn an_unknown_bundle_id_is_ignored_including_real_chrome_itself() {
        for id in ["com.google.Chrome", "com.apple.Safari", "com.sritamnanda.smoothoperator", "com.sritamnanda.smoothoperator.debug", "", "COM.GOOGLE.CHROME.FOR.TESTING.evil"] {
            let got = resolve(Some("/Applications/Google Chrome.app"), &|_| Some(id.to_string()));
            assert_eq!(got, real_chrome(), "bundle id {id:?}");
        }
    }

    #[test]
    fn a_failed_bundle_id_lookup_is_ignored() {
        assert_eq!(resolve(Some(APP), &|_| None), real_chrome());
    }
}

// ---- T2: a release build never honours the override, whatever the env says ----
#[cfg(not(debug_assertions))]
mod release_resolve {
    use super::*;

    #[test]
    fn t2_release_build_has_the_override_compiled_out() {
        assert!(!std::hint::black_box(crate::so::exec::test_browser::COMPILED), "COMPILED must be false in release");
    }

    #[test]
    fn t2_with_the_env_flag_set_and_an_allowed_app_a_release_build_still_returns_google_chrome() {
        std::env::set_var(crate::so::exec::test_browser::ENV_FLAG, "/Applications/Google Chrome for Testing.app");
        for id in ALLOWED_BUNDLE_IDS {
            let got = resolve(Some("/Applications/Google Chrome for Testing.app"), &|_| Some((*id).to_string()));
            assert_eq!(got, real_chrome(), "{id}");
        }
        for v in [None, Some(""), Some("relative.app"), Some("/x/y")] {
            assert_eq!(resolve(v, &always(CFT_ID)), real_chrome());
        }
        assert_eq!(real_chrome().name, "Google Chrome");
        std::env::remove_var(crate::so::exec::test_browser::ENV_FLAG);
    }
}
