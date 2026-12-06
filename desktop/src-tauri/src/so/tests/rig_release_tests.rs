// SPDX-License-Identifier: FSL-1.1-MIT
//! Rig T3 (draft/rig-plan.md): the shipped binary does not contain the test-browser override. Same method as
//! step 3's I8 (`rules_release_tests.rs`), in its own file because the step-3 test files are frozen (step-4 check d6).
use std::path::PathBuf;

/// Strings that must never be in a release binary: the rig's env flag and its two debug-only log keywords.
const FORBIDDEN: [&str; 3] = ["SO_TEST_BROWSER", "test_browser=active", "test_browser=rejected"];

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

fn leaks(bytes: &[u8]) -> Vec<&'static str> {
    FORBIDDEN.iter().copied().filter(|n| contains(bytes, n.as_bytes())).collect()
}

#[test]
fn the_byte_search_finds_the_planted_flag_and_stays_quiet_on_clean_bytes() {
    assert_eq!(leaks(b"xx SO_TEST_BROWSER=/Applications/x.app yy"), vec!["SO_TEST_BROWSER"]);
    assert_eq!(leaks(b"a test_browser=active b"), vec!["test_browser=active"]);
    assert_eq!(leaks(b"a test_browser=rejected b"), vec!["test_browser=rejected"]);
    assert!(leaks(b"Heard: nothing to see, Google Chrome, com.google.Chrome").is_empty());
}

/// `#[ignore]`: needs the release binary from the CI dmg. COMPILE-ONLY for the tester; Claude runs it:
/// `SO_RELEASE_BIN=<path to Smooth Operator.app/Contents/MacOS/smooth-operator> cargo test --lib t3_ -- --ignored`
#[test]
#[ignore]
fn t3_the_release_binary_does_not_contain_so_test_browser() {
    let path = PathBuf::from(std::env::var_os("SO_RELEASE_BIN").expect("set SO_RELEASE_BIN to the release app binary"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("cannot read {path:?}: {e}"));
    // Positive controls: our app binary, and it still knows real Chrome by name (so a clean result means something).
    assert!(contains(&bytes, b"Heard: "), "{path:?} does not look like the app binary: no \"Heard: \" string");
    assert!(contains(&bytes, b"Google Chrome"), "the release binary has no \"Google Chrome\" string: is it a step-6 build?");
    assert!(bytes.len() > 1_000_000, "binary suspiciously small: {} bytes", bytes.len());
    let found = leaks(&bytes);
    assert!(found.is_empty(), "rig override strings found in the release binary: {found:?}");
}
