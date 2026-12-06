// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 7a static checks X2, X3, X4, X5, X6 (scoped to `so/safety` and `paste.rs`), X10, X11. Read files only; never
//! compile app code. Same style as step6_checks.rs.
//! Run: `cargo test --manifest-path tests/strip-checks/Cargo.toml --test step7a_checks`.
//! Numbers match draft/step-7a-plan.md (Rev 4), "Static". X1, X7-X9 come with their increments (5, 6).

use std::fs;
use std::path::{Path, PathBuf};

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
fn files_under(rel: &str, exts: &[&str]) -> Vec<PathBuf> {
    let mut v = vec![];
    walk(&p(rel), &mut v);
    v.retain(|f| f.extension().is_some_and(|x| exts.iter().any(|e| x == *e)));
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
fn assert_none(what: &str, hits: Vec<String>) {
    assert!(hits.is_empty(), "{what}: {} hit(s), first: {:#?}", hits.len(), &hits[..hits.len().min(8)]);
}
const SO: &str = "desktop/src-tauri/src/so";
const EXEC: &str = "desktop/src-tauri/src/so/exec";
const SAFETY: &str = "desktop/src-tauri/src/so/safety";
const PASTE: &str = "desktop/src-tauri/src/so/exec/paste.rs";
const APPROVAL: &str = "desktop/src-tauri/src/so/safety/approval.rs";
const HOTKEY_MOD: &str = "desktop/src-tauri/src/so/hotkey/mod.rs";
const DEBUG_INPUT: &str = "desktop/src-tauri/src/so/rules/debug_input.rs";

/// Removes every `#[cfg(test)]` item so scans look at shipped code only.
fn strip_cfg_test(src: &str) -> String {
    let lines: Vec<&str> = src.lines().collect();
    let (mut out, mut i) = (String::new(), 0);
    while i < lines.len() {
        if lines[i].trim_start().starts_with("#[cfg(test)]") {
            i += 1;
            let (mut depth, mut seen) = (0i32, false);
            while i < lines.len() {
                let l = lines[i];
                for c in l.chars() {
                    match c {
                        '{' => {
                            depth += 1;
                            seen = true;
                        }
                        '}' => depth -= 1,
                        _ => {}
                    }
                }
                i += 1;
                if (seen && depth <= 0) || (!seen && l.trim_end().ends_with(';')) {
                    break;
                }
            }
            continue;
        }
        out.push_str(lines[i]);
        out.push('\n');
        i += 1;
    }
    out
}
/// Shipped, non-comment code lines of the given .rs files (`so/tests` is never shipped code).
fn code_of(files: Vec<PathBuf>) -> Vec<(String, usize, String)> {
    let mut out = vec![];
    for f in files {
        if relp(&f).contains("/so/tests/") {
            continue;
        }
        let txt = strip_cfg_test(&fs::read_to_string(&f).unwrap_or_default());
        for (i, l) in txt.lines().enumerate() {
            if !is_comment(l) {
                out.push((relp(&f), i + 1, l.to_string()));
            }
        }
    }
    out
}
fn rust_code(dir: &str) -> Vec<(String, usize, String)> {
    code_of(files_under(dir, &["rs"]))
}
fn file_code(rel: &str) -> Vec<(String, usize, String)> {
    assert!(p(rel).is_file(), "{rel} is missing");
    code_of(vec![p(rel)])
}
fn hits(code: Vec<(String, usize, String)>, needles: &[&str]) -> Vec<String> {
    code.into_iter().filter(|(_, _, l)| needles.iter().any(|n| l.contains(n))).map(|(f, i, l)| format!("{f}:{i}: {}", l.trim())).collect()
}
fn fn_body(src: &str, head: &str) -> String {
    let at = src.find(head).unwrap_or_else(|| panic!("{head} not found"));
    let open = at + src[at..].find('{').expect("body");
    let mut depth = 0;
    for (i, c) in src[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return src[open..open + i + 1].to_string();
                }
            }
            _ => {}
        }
    }
    panic!("unbalanced braces after {head}")
}
const LOG_NEEDLES: [&str; 12] = ["log::", "tracing::", "info!(", "debug!(", "warn!(", "error!(", "trace!(", "println!(", "eprintln!(", "print!(", "eprint!(", "dbg!("];

#[test]
fn scanners_can_fail() {
    let kept = strip_cfg_test("fn a() {}\n#[cfg(test)]\nfn t() { x.unwrap(); }\nfn b() {}\n");
    assert!(!kept.contains("unwrap") && kept.contains("fn b()"));
    let code = vec![("f.rs".to_string(), 1usize, "    log::info!(\"x\");".to_string()), ("f.rs".to_string(), 2, "let a = 1;".to_string())];
    assert_eq!(hits(code, &LOG_NEEDLES).len(), 1);
    assert!(fn_body("pub fn start(a: u8) { let x = HashSet::new(); }", "pub fn start(").contains("HashSet"));
    assert!(is_comment("  // x") && !is_comment("let a = 1; // x"));
    // the scoped file lists exist: a rename would make every check below vacuous
    for f in [PASTE, APPROVAL, HOTKEY_MOD, DEBUG_INPUT, "desktop/src-tauri/src/so/exec/executor.rs"] {
        assert!(p(f).is_file(), "{f} is missing");
    }
    assert!(!files_under(SAFETY, &["rs"]).is_empty());
}

// ---- X2: risk is recomputed and gated ----
#[test]
fn x02_exec_never_reads_step_risk_and_uses_op_risk_and_gate() {
    let ex: String = file_code("desktop/src-tauri/src/so/exec/executor.rs").into_iter().map(|x| x.2).collect::<Vec<_>>().join("\n");
    assert!(ex.contains("op_risk("), "executor.rs must call op_risk(");
    // `gate` comes from so::safety::risk (the executor's own link-state closure is also called `gate`, so a bare
    // `gate(` match would be a false positive).
    let imports_gate = ex.split("use ").filter(|s| s.starts_with("crate::so::safety::risk")).any(|s| s.split(';').next().unwrap_or("").contains("gate"));
    assert!(imports_gate && ex.contains("gate(op_risk(") || ex.contains("risk::gate("), "executor.rs must call safety::risk::gate on op_risk (the one place a risk becomes Run / Park / Refuse)");
    assert_none("`.risk` read in so/exec", hits(rust_code(EXEC), &[".risk"]).into_iter().filter(|h| !h.contains(".risk_of")).collect());
}

// ---- X3: the panel page has no IPC and no HTML parsing ----
const PANEL_DIR: &str = "desktop/src/so/panel";
const X3_NEEDLES: [&str; 6] = ["invoke", "__TAURI__", "innerHTML", "outerHTML", "insertAdjacentHTML", "@tauri-apps"];
fn is_page_comment(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("//") || t.starts_with("/*") || t.starts_with('*') || t.starts_with("<!--")
}
fn page_hits(files: &[PathBuf], needles: &[&str]) -> Vec<String> {
    let mut out = vec![];
    for f in files {
        let src = fs::read_to_string(f).unwrap_or_else(|e| panic!("cannot read {}: {e}", f.display()));
        for (i, l) in src.lines().enumerate() {
            if !is_page_comment(l) && needles.iter().any(|n| l.contains(n)) {
                out.push(format!("{}:{}: {}", f.strip_prefix(root()).unwrap_or(f).display(), i + 1, l.trim()));
            }
        }
    }
    out
}
#[test]
fn x03_panel_page_has_no_invoke_no_tauri_global_and_no_inner_html() {
    let files = files_under(PANEL_DIR, &["ts", "js", "html"]);
    let names: Vec<String> = files.iter().map(|f| relp(f)).collect();
    for want in ["index.html", "main.ts", "render.ts"] {
        assert!(names.iter().any(|n| n.ends_with(want)), "{want} missing under {PANEL_DIR}: {names:?}");
    }
    assert_none("IPC or HTML parsing in the panel page", page_hits(&files, &X3_NEEDLES));
}
#[test]
fn x03_scanner_can_fail_and_skips_comments() {
    let dir = std::env::temp_dir().join(format!("so-x3-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let f = dir.join("a.ts");
    fs::write(&f, "// innerHTML in a comment is fine\nel.innerHTML = x;\nconst a = window.__TAURI__;\nawait invoke(\"x\");\n").unwrap();
    assert_eq!(page_hits(&[f], &X3_NEEDLES).len(), 3);
    let _ = fs::remove_dir_all(&dir);
}

// ---- X4: no logging in safety or paste.rs ----
#[test]
fn x04_no_log_macros_in_so_safety_or_paste() {
    let mut code = rust_code(SAFETY);
    code.extend(file_code(PASTE));
    assert!(!code.is_empty());
    assert_none("log macros in so/safety/** or paste.rs", hits(code, &LOG_NEEDLES));
}

// ---- X5: Grant has no derive and is built only in approval.rs ----
#[test]
fn x05_grant_has_no_derive_and_is_built_only_in_approval_rs() {
    let src = read(APPROVAL);
    let lines: Vec<&str> = src.lines().collect();
    let at = lines.iter().position(|l| l.trim_start().starts_with("pub struct Grant")).expect("pub struct Grant");
    let mut i = at;
    while i > 0 {
        i -= 1;
        let t = lines[i].trim();
        if t.starts_with("#[") {
            assert!(!t.contains("derive"), "Grant must not derive anything (no Clone, no Debug): {t}");
        } else if !(t.starts_with("///") || t.is_empty()) {
            break;
        }
    }
    let outside: Vec<String> = hits(rust_code(SO), &["Grant {"]).into_iter().filter(|h| !h.starts_with(APPROVAL)).collect();
    assert_none("`Grant {` outside approval.rs (a Grant is built only by the desk)", outside);
    let sk: Vec<String> = hits(rust_code(SO), &["impl Clone for Grant", "impl Copy for Grant", "impl Default for Grant", "impl From<"]).into_iter().filter(|h| h.contains("Grant")).collect();
    assert_none("manual trait impls that would copy or forge a Grant", sk);
}

// ---- X6 (scoped): no unwrap / expect in so/safety and paste.rs ----
#[test]
fn x06_no_unwrap_or_expect_in_so_safety_or_paste() {
    let mut code = rust_code(SAFETY);
    code.extend(file_code(PASTE));
    assert!(!code.is_empty());
    assert_none("unwrap/expect in so/safety/** or paste.rs", hits(code, &[".unwrap()", ".expect(", ".unwrap_err()", ".expect_err("]));
}

// ---- X10: one swallow set, filled only by the desk ----
#[test]
fn x10_swallow_set_fill_only_in_approval_rs_and_start_builds_no_hash_set() {
    let outside: Vec<String> = hits(rust_code(SO), &[".fill()"]).into_iter().filter(|h| !h.starts_with(APPROVAL)).collect();
    assert_none("`SwallowSet::fill()` called outside approval.rs", outside);
    // Review S5: look at code only, never at comments (a comment once satisfied this check).
    let hk = no_comment_lines(&strip_cfg_test(&read(HOTKEY_MOD)));
    let body = no_comment_lines(&fn_body(&hk, "pub fn start("));
    assert!(!body.contains("HashSet"), "start() must pass the one shared swallow set, never build a fresh blocking set:\n{body}");
    assert!(
        body.contains("swallow_set(") || body.contains("swallow_keys("),
        "start()'s code (not a comment) must take the shared swallow_set()/swallow_keys():\n{body}"
    );
    // `HashSet::new` only inside `BlockingKeys::new`, which runs once for the one `SWALLOW` static.
    let new_body = fn_body(&hk[hk.find("impl BlockingKeys").expect("impl BlockingKeys")..], "fn new(");
    let outside = hk.replacen(&new_body, "", 1);
    assert!(new_body.contains("HashSet::new"), "BlockingKeys::new builds the one set");
    assert!(!outside.contains("HashSet::new") && !outside.contains("HashSet::default") && !outside.contains("HashSet::with_capacity"), "a HashSet is built outside BlockingKeys::new in hotkey/mod.rs");
}

/// Drops whole-line `//` comments (doc comments included).
fn no_comment_lines(src: &str) -> String {
    src.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
}

#[test]
fn x10_scanner_ignores_comments() {
    let src = "fn start() {\n    // swallow_set( in a comment\n    let a = 1;\n}";
    assert!(!no_comment_lines(src).contains("swallow_set("));
    assert!(no_comment_lines("fn start() { swallow_keys().handle() }").contains("swallow_keys("));
}

// ---- X11: the debug input never reaches Controls or the desk ----
#[test]
fn x11_debug_input_never_reaches_controls_or_the_desk() {
    let code = file_code(DEBUG_INPUT);
    assert_none("rules/debug_input.rs touches the safety layer", hits(code, &["Controls", "Desk", "safety::", "ChordKey", "swallow"]));
}
