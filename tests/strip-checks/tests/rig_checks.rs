// SPDX-License-Identifier: FSL-1.1-MIT
//! Rig static checks T1 and T4 (test-browser override + separate debug identity). Read files only; never
//! compile app code. Same style as step3_checks.rs. Numbers match draft/rig-plan.md.
//! Run: `cargo test --manifest-path tests/strip-checks/Cargo.toml --test rig_checks`.

use std::fs;
use std::path::{Path, PathBuf};

const SRC: &str = "desktop/src-tauri/src";
const GATE: &str = "cfg(debug_assertions)";
const FLAG_LITERAL: &str = "SO_TEST_BROWSER";
const DEBUG_ID: &str = "com.sritamnanda.smoothoperator.debug";
const RELEASE_ID: &str = "com.sritamnanda.smoothoperator";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}
fn p(rel: &str) -> PathBuf {
    root().join(rel)
}
fn read(rel: &str) -> String {
    fs::read_to_string(p(rel)).unwrap_or_else(|e| panic!("cannot read {rel}: {e}"))
}
fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let path = e.path();
        if path.is_dir() {
            walk(&path, out);
        } else {
            out.push(path);
        }
    }
}
fn files_under(rel: &str) -> Vec<PathBuf> {
    let mut v = vec![];
    walk(&p(rel), &mut v);
    v.sort();
    v
}
fn relp(f: &Path) -> String {
    f.strip_prefix(root()).unwrap().to_string_lossy().to_string()
}
fn is_comment(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("//") || t.starts_with("/*") || t.starts_with('*')
}
fn non_test(src: &str) -> String {
    src.split("#[cfg(test)]").next().unwrap().to_string()
}
fn no_hits(what: &str, hits: Vec<String>) {
    assert!(hits.is_empty(), "{what}: {} hit(s): {:#?}", hits.len(), &hits[..hits.len().min(8)]);
}

/// 1-based lines that mention `needle` in code (not a comment).
fn mentions(src: &str, needle: &str) -> Vec<usize> {
    src.lines().enumerate().filter(|(_, l)| !is_comment(l) && l.contains(needle)).map(|(i, _)| i + 1).collect()
}
/// Of those lines, the ones with no `#[cfg(debug_assertions)]` on the line or in the 8 lines before it.
fn ungated(src: &str, needle: &str) -> Vec<usize> {
    let lines: Vec<&str> = src.lines().collect();
    mentions(src, needle)
        .into_iter()
        .filter(|n| {
            let i = n - 1;
            !lines[i.saturating_sub(8)..=i].iter().any(|x| x.contains(GATE))
        })
        .collect()
}

#[test]
fn t1_the_checker_flags_an_ungated_read_and_accepts_a_gated_one() {
    let bad = "fn setup() {\n    let x = std::env::var(test_browser::ENV_FLAG);\n}\n";
    assert_eq!(ungated(bad, "test_browser::ENV_FLAG"), vec![2]);
    let good = "fn setup() {\n    #[cfg(debug_assertions)]\n    let x = std::env::var(test_browser::ENV_FLAG);\n}\n";
    assert!(ungated(good, "test_browser::ENV_FLAG").is_empty());
    assert!(mentions("// SO_TEST_BROWSER only in a comment\n", FLAG_LITERAL).is_empty());
}

/// Every non-test source file except `exec/test_browser.rs` itself.
fn app_sources() -> Vec<(String, String)> {
    files_under(SRC)
        .into_iter()
        .filter(|f| f.extension().is_some_and(|x| x == "rs"))
        .map(|f| (relp(&f), fs::read_to_string(&f).unwrap_or_default()))
        .filter(|(r, _)| !r.contains("/so/tests/") && !r.ends_with("exec/test_browser.rs"))
        .map(|(r, t)| (r, non_test(&t)))
        .collect()
}

#[test]
fn t1_the_env_var_is_read_in_one_place_only_and_that_place_is_debug_gated() {
    let mut reads = vec![];
    let mut ungated_hits = vec![];
    for (r, txt) in app_sources() {
        for (i, line) in txt.lines().enumerate() {
            if is_comment(line) {
                continue;
            }
            let names_flag = line.contains(FLAG_LITERAL) || line.contains("test_browser::ENV_FLAG");
            // Importing the constant by name would hide later reads from this scan.
            if line.trim_start().starts_with("use ") && line.contains("test_browser") && line.contains("ENV_FLAG") {
                ungated_hits.push(format!("{r}:{}: import the module, not the constant: `test_browser::ENV_FLAG`", i + 1));
            }
            if names_flag && (line.contains("env::var") || line.contains("var_os")) {
                reads.push((r.clone(), i + 1));
            }
        }
        for needle in [FLAG_LITERAL, "test_browser::ENV_FLAG"] {
            for n in ungated(&txt, needle) {
                ungated_hits.push(format!("{r}:{n}: `{needle}` is not under #[cfg(debug_assertions)]"));
            }
        }
    }
    no_hits("SO_TEST_BROWSER outside the debug gate", ungated_hits);
    assert_eq!(reads.len(), 1, "SO_TEST_BROWSER must be read exactly once (in setup), found {reads:?}");
    assert!(reads[0].0.ends_with("so/stt/mod.rs"), "the single read must be in so/stt/mod.rs (setup, next to SO_DEBUG_INPUT), found {reads:?}");
}

#[test]
fn t1_the_read_is_in_the_debug_only_setup_path_not_in_the_executor_or_the_opener() {
    let real = non_test(&read(&format!("{SRC}/so/exec/real.rs")));
    let code: String = real.lines().filter(|l| !is_comment(l)).collect::<Vec<_>>().join("\n");
    assert!(!code.contains("env::var"), "exec/real.rs must not read the environment: the browser is passed in");
    assert!(!code.contains(FLAG_LITERAL) && !code.contains("ENV_FLAG"));
    // The stt setup hands the resolved browser on (resolve is called there, with the debug gate on the read).
    let stt = non_test(&read(&format!("{SRC}/so/stt/mod.rs")));
    assert!(stt.contains("test_browser::resolve"), "so/stt/mod.rs must call test_browser::resolve with the env value");
}

#[test]
fn t1_test_browser_module_is_pure_it_never_reads_env_or_touches_the_system() {
    let txt = non_test(&read(&format!("{SRC}/so/exec/test_browser.rs")));
    let code: String = txt.lines().filter(|l| !is_comment(l)).collect::<Vec<_>>().join("\n");
    for bad in ["env::var", "env::vars", "Command", "fs::", "plist", "TcpStream", "std::process"] {
        assert!(!code.contains(bad), "test_browser.rs must stay pure: found `{bad}`");
    }
    // The only mention of the literal is the constant's definition.
    let n = mentions(&txt, FLAG_LITERAL);
    assert_eq!(n.len(), 1, "SO_TEST_BROWSER appears once in test_browser.rs (the ENV_FLAG constant), found lines {n:?}");
    assert!(txt.lines().nth(n[0] - 1).unwrap().contains("ENV_FLAG"));
    // The release answer comes from the compile-time flag, not from a runtime switch.
    assert!(code.contains("cfg!(debug_assertions)"), "COMPILED must be cfg!(debug_assertions)");
}

const LOG_ACTIVE: &str = "test_browser=active";
const LOG_REJECTED: &str = "test_browser=rejected";

/// Lines of `src` in code (not comments) whose text holds `needle`.
fn log_lines(src: &str, needle: &str) -> Vec<String> {
    src.lines().filter(|l| !is_comment(l) && l.contains(needle)).map(|l| l.trim().to_string()).collect()
}

#[test]
fn t1_the_debug_setup_logs_test_browser_active_or_rejected_and_nothing_else_about_it() {
    // Fix round 1: run.sh waits for `test_browser=active` before any phrase, so the app must say which it was.
    // s02 (frozen) allows log macros in so/stt/ only in metrics.rs, so the two keyword lines live there, in
    // `#[cfg(debug_assertions)] pub fn test_browser(active: bool)`, and stt/mod.rs only calls it.
    let m = non_test(&read(&format!("{SRC}/so/stt/metrics.rs")));
    for needle in [LOG_ACTIVE, LOG_REJECTED] {
        let hits = log_lines(&m, needle);
        assert_eq!(hits.len(), 1, "so/stt/metrics.rs must log `{needle}` exactly once, found {hits:?}");
        let line = &hits[0];
        assert!(line.contains("log::") || line.contains("info!") || line.contains("warn!"), "`{needle}` must be in a log call: {line}");
        // Keyword only: no format arguments, so no path or other text can ride along.
        assert!(!line.contains('{') && line.matches(',').count() == 0, "`{needle}` log line must carry no arguments: {line}");
        assert!(ungated(&m, needle).is_empty(), "`{needle}` must sit under #[cfg(debug_assertions)] (release never logs it)");
    }
    assert_ne!(log_lines(&m, LOG_ACTIVE), log_lines(&m, LOG_REJECTED));
    // The function: debug-only, exact signature, and it is the only place those keywords are chosen.
    let sig = "pub fn test_browser(active: bool)";
    let at = m.find(sig).unwrap_or_else(|| panic!("so/stt/metrics.rs must define `{sig}`"));
    let before: Vec<&str> = m[..at].lines().rev().take(3).collect();
    assert!(before.iter().any(|l| l.contains(GATE)), "`{sig}` must carry #[cfg(debug_assertions)] directly above it");
    // stt/mod.rs: reads the env, resolves, and reports through metrics; no keyword and no log macro of its own.
    let stt = non_test(&read(&format!("{SRC}/so/stt/mod.rs")));
    assert!(stt.contains("std::env::var(test_browser::ENV_FLAG)"), "so/stt/mod.rs must read the env value");
    assert!(stt.contains("metrics::test_browser("), "configured_browser must call metrics::test_browser(..)");
    assert!(ungated(&stt, "metrics::test_browser(").is_empty(), "the call must sit inside the debug-gated configured_browser");
    for needle in [LOG_ACTIVE, LOG_REJECTED] {
        assert!(log_lines(&stt, needle).is_empty(), "so/stt/mod.rs must not hold `{needle}` (s02): it lives in metrics.rs");
    }
}

#[test]
fn t1_the_log_keywords_appear_nowhere_outside_the_debug_setup() {
    let mut other = vec![];
    for (r, txt) in app_sources() {
        if r.ends_with("so/stt/metrics.rs") {
            continue;
        }
        for needle in [LOG_ACTIVE, LOG_REJECTED] {
            if !log_lines(&txt, needle).is_empty() {
                other.push(format!("{r}: {needle}"));
            }
        }
    }
    no_hits("test_browser log keywords outside so/stt/metrics.rs", other);
    // The pure module logs nothing.
    let tb = non_test(&read(&format!("{SRC}/so/exec/test_browser.rs")));
    assert!(log_lines(&tb, "log::").is_empty() && log_lines(&tb, "println!").is_empty());
}

#[test]
fn t1_the_log_checker_flags_an_argument_carrying_line() {
    let line = r#"log::info!("test_browser=active path={}", p)"#;
    assert!(line.contains("{}"));
    let ok = r#"log::info!("test_browser=active")"#;
    assert!(!ok.contains('{') && ok.matches(',').count() == 0);
}

#[test]
fn t1_a_rejected_override_fails_closed_blocked_is_defined_and_used() {
    let tb = non_test(&read(&format!("{SRC}/so/exec/test_browser.rs")));
    assert!(tb.contains("pub fn blocked() -> BrowserId"), "test_browser.rs must define `pub fn blocked() -> BrowserId`");
    assert!(tb.contains("pub fn is_blocked(&self) -> bool"), "BrowserId must have `pub fn is_blocked(&self) -> bool`");
    // resolve must not hand back real Chrome from the rejection branches: only the release/unset paths may.
    let resolve = tb.split("pub fn resolve").nth(1).expect("resolve").split("\n}\n").next().unwrap();
    assert!(resolve.contains("blocked()"), "resolve must return blocked() for a present-but-invalid value");
    let real_returns = resolve.matches("real_chrome()").count();
    assert!(real_returns <= 2, "resolve may return real_chrome() only for release and for unset/blank (found {real_returns} uses)");
    // The opener must refuse a blocked identity before it searches for Chrome.
    let real = non_test(&read(&format!("{SRC}/so/exec/real.rs")));
    let front = real.split("fn front(&self)").nth(1).expect("front").split("\n    }\n").next().unwrap();
    assert!(front.contains("is_blocked()"), "ChromeOpener::front must check is_blocked() first");
    assert!(front.find("is_blocked()").unwrap() < front.find("SystemCatalog").unwrap_or(usize::MAX));
    // The catalog must drop Chrome names for a blocked identity.
    let cat = real.split("impl AppCatalog for BrowserCatalog").nth(1).expect("BrowserCatalog impl").split("\n}\n").next().unwrap();
    assert!(cat.contains("is_blocked()") && cat.contains("is_chrome_name"), "BrowserCatalog::list must drop Chrome names when blocked");
}

#[test]
fn t1_release_profile_still_does_not_turn_debug_assertions_on() {
    let v: toml::Value = toml::from_str(&read("desktop/src-tauri/Cargo.toml")).unwrap();
    let rel = v.get("profile").and_then(|p| p.get("release")).expect("[profile.release]");
    assert!(rel.get("debug-assertions").is_none());
}

// ---- T4: the debug identity differs from release and never reaches CI ----
fn json(rel: &str) -> serde_json::Value {
    serde_json::from_str(&read(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

#[test]
fn t4_the_debug_overlay_sets_its_own_identifier_and_product_name() {
    let o = json("desktop/src-tauri/tauri.debug.json");
    assert_eq!(o["identifier"], DEBUG_ID);
    assert_eq!(o["productName"], "SO Debug");
    let main = json("desktop/src-tauri/tauri.conf.json");
    assert_eq!(main["identifier"], RELEASE_ID, "the release identifier must stay as it is");
    assert_ne!(o["identifier"], main["identifier"]);
    assert_ne!(o["productName"], main["productName"]);
    assert!(DEBUG_ID.starts_with(RELEASE_ID) && DEBUG_ID != RELEASE_ID);
}

#[test]
fn t4_the_overlay_changes_nothing_about_signing_updates_or_plugins() {
    let o = json("desktop/src-tauri/tauri.debug.json");
    let text = o.to_string();
    for bad in ["signingIdentity", "updater", "createUpdaterArtifacts", "pubkey", "plugins", "endpoints", "capabilities", "csp"] {
        assert!(!text.contains(bad), "tauri.debug.json must not set `{bad}`");
    }
    let keys: Vec<String> = o.as_object().unwrap().keys().cloned().collect();
    for k in &keys {
        assert!(["$schema", "productName", "identifier"].contains(&k.as_str()), "unexpected overlay key `{k}` (plan R8: identifier + productName only)");
    }
}

#[test]
fn t4_no_file_under_dot_github_references_the_debug_overlay() {
    let mut hits = vec![];
    for f in files_under(".github") {
        let t = fs::read_to_string(&f).unwrap_or_default();
        if t.contains("tauri.debug") || t.contains("smoothoperator.debug") || t.contains("SO Debug") {
            hits.push(relp(&f));
        }
    }
    no_hits("CI references the debug overlay", hits);
    // Positive control: the workflows are really there and were scanned.
    assert!(!files_under(".github/workflows").is_empty(), ".github/workflows is empty: the scan proved nothing");
}

#[test]
fn t4_the_release_config_and_package_scripts_do_not_reference_the_overlay() {
    for rel in ["desktop/src-tauri/tauri.conf.json", "desktop/package.json", "package.json"] {
        assert!(!read(rel).contains("tauri.debug"), "{rel} references tauri.debug.json");
    }
}
