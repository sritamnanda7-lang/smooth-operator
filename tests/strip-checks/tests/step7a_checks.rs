// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 7a static checks X2, X3, X4, X5, X6 (scoped to `so/safety` and `paste.rs`), X10, X11. Read files only; never
//! compile app code. Same style as step6_checks.rs.
//! Run: `cargo test --manifest-path tests/strip-checks/Cargo.toml --test step7a_checks`.
//! Numbers match draft/step-7a-plan.md (Rev 4), "Static". X7 comes with the end of 7a. Increment 6 adds X1, X8, X9, T1 and the
//! wiring checks W1-W7 at the end of this file (review inc3 S5, inc4 N7).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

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


// =====================================================================================================
// Increment 6: wiring (W1-W7), tray (T1), core files (X1), extension + Tauri surface (X8, X9)
// =====================================================================================================
const REAL: &str = "desktop/src-tauri/src/so/exec/real.rs";
const TRAY: &str = "desktop/src-tauri/src/tray.rs";
const SINK: &str = "desktop/src-tauri/src/so/stt/sink.rs";
/// The branch base (main's merge of the brain fix). `01cd8b1` (cookie/url RUSTSEC bump) came in after it by merge.
const BRANCH_BASE: &str = "d012450";
const STEP6: &str = "step-6";

#[path = "common/lock_allow.rs"]
mod lock_allow;

fn git(args: &[&str]) -> std::process::Output {
    Command::new("git").args(args).current_dir(root()).output().expect("run git")
}
fn require_ref(r: &str) {
    let o = git(&["rev-parse", "--verify", "--quiet", &format!("{r}^{{commit}}")]);
    assert!(o.status.success(), "git ref {r} not found: run `git fetch --tags` (and fetch full history)");
}
fn git_text(args: &[&str]) -> String {
    let o = git(args);
    assert!(o.status.success(), "git {args:?} failed: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).to_string()
}
/// Shipped code lines (comments and `#[cfg(test)]` items dropped) of every .rs under `so/`, with their file.
fn so_code() -> Vec<(String, usize, String)> {
    rust_code(SO)
}
fn hits_in(code: &[(String, usize, String)], files: &[&str], needles: &[&str]) -> Vec<String> {
    code.iter()
        .filter(|(f, _, l)| files.iter().any(|x| f.ends_with(x)) && needles.iter().any(|n| l.contains(n)))
        .map(|(f, i, l)| format!("{f}:{i}: {}", l.trim()))
        .collect()
}

#[test]
fn inc6_scanners_can_fail() {
    let code = vec![("a/real.rs".to_string(), 1usize, "let d = Desk::new(a, b, Arc::new(Inert), c, Arc::new(|| false));".to_string())];
    assert_eq!(hits_in(&code, &["real.rs"], &["Inert", "|| false"]).len(), 1);
    assert!(hits_in(&code, &["wire.rs"], &["Inert"]).is_empty(), "other files are not scanned");
    assert!(p(REAL).is_file() && p(TRAY).is_file() && p(SINK).is_file());
}

// ---- W1-W7: `real.rs` no longer wires inert pieces (review inc3 S5 / inc4 N7) ----
#[test]
fn w1_real_rs_has_no_inert_effects_and_no_constant_false_busy() {
    let bad = hits_in(&so_code(), &["so/exec/real.rs"], &["Inert", "|| false", "||false"]);
    assert_none("real.rs still wires an `Inert` log/swallow set or `busy = || false` (A9 would break: review inc3 S5)", bad);
    let all = hits(so_code(), &["struct Inert"]);
    assert_none("an `Inert` stand-in type is left in so/", all);
}

#[test]
fn w2_the_desks_busy_reads_the_executor() {
    let h = hits_in(&so_code(), &["so/exec/real.rs", "so/safety/wire.rs"], &[".busy()", "Executor::busy"]);
    assert!(!h.is_empty(), "the code that builds the desk (real.rs or safety/wire.rs) must give it a `busy` that calls Executor::busy (A9)");
}

#[test]
fn w3_the_desk_gets_the_one_shared_hotkey_swallow_set() {
    let h: Vec<String> = hits(so_code(), &["swallow_set()"]).into_iter().filter(|h| !h.contains("hotkey/mod.rs")).collect();
    assert!(!h.is_empty(), "nothing outside hotkey/mod.rs passes `swallow_set()` to the desk: the real keys would never be swallowed");
}

#[test]
fn w4_the_real_controls_exist_and_the_sink_gets_them() {
    let ctl: Vec<String> = hits(so_code(), &["DeskControls::new("]);
    assert!(!ctl.is_empty(), "no shipped code builds `DeskControls`: chords and Esc x 2 would reach nothing");
    let sink: Vec<String> = hits(so_code(), &[".with_controls("]);
    assert!(!sink.is_empty(), "no shipped code calls `.with_controls(`: the watcher and the spoken stop reach no `Controls`");
    let ui = hits(so_code(), &["PanelUi::new(", "reshow_on_hide("]);
    assert!(ui.len() >= 2, "the panel side (ControlsUi over the sink's TaggedPanel, and the re-show on hide) is not wired: {ui:?}");
}

#[test]
fn w5_one_file_activity_under_app_data_and_the_startup_prune_runs_once() {
    let news: Vec<String> = hits(so_code(), &["FileActivity::new("]);
    assert_eq!(news.len(), 1, "exactly one FileActivity is built (it prunes at construction, so two would prune twice): {news:?}");
    let dir: Vec<String> = hits(so_code(), &["activity_dir(", "file_activity("]).into_iter().filter(|h| !h.contains("safety/activity.rs")).collect();
    assert!(!dir.is_empty(), "the wiring must build the log under `<app data>/activity` (activity_dir / file_activity)");
    let prunes: Vec<String> = hits(so_code(), &["prune("]).into_iter().filter(|h| !h.contains("safety/activity.rs")).collect();
    assert_none("prune called outside activity.rs (the startup prune is FileActivity::new's)", prunes);
}

#[test]
fn w6_the_executor_and_the_desk_share_one_log_value() {
    let code = so_code();
    let wire_like: Vec<&(String, usize, String)> = code.iter().filter(|(f, _, _)| f.ends_with("so/exec/real.rs") || f.ends_with("so/safety/wire.rs")).collect();
    let text: String = wire_like.iter().map(|x| x.2.as_str()).collect::<Vec<_>>().join("\n");
    assert!(text.contains("Desk::new(") && text.contains("Executor::new("), "the desk and the executor are built together in real.rs/wire.rs");
    assert!(!text.contains("log: Arc::new("), "the executor's `log:` must be the shared log value, not a fresh one");
}

#[test]
fn w7_no_new_helper_thread_name_and_no_unnamed_thread_in_safety_or_exec() {
    // M8 (plan (p)): the only threads are the ones reviewed. A new name needs a review and an entry here.
    const KNOWN: [&str; 16] = [
        "so-resume", "so-prune", "so-draft", "so-debug-input", "so-approval", "so-key-forwarder", "so-token-read", "so-keyget", "so-hotkey-watcher",
        "so-mic-ready", "so-speech", "so-inject", "so-talk-timer", "so-transcribe", "so-panel-hide", "so-clear-hide",
    ];
    let mut unknown = vec![];
    for (f, i, l) in so_code() {
        if let Some(at) = l.find(".name(\"") {
            let rest = &l[at + 7..];
            let name = rest.split('"').next().unwrap_or("");
            if !KNOWN.contains(&name) {
                unknown.push(format!("{f}:{i}: {name}"));
            }
        }
    }
    assert_none("thread name not in the reviewed list (an idle or new thread needs review)", unknown);
    let unnamed: Vec<String> = hits(rust_code(SAFETY), &["thread::spawn("]).into_iter().chain(hits(rust_code(EXEC), &["thread::spawn("])).collect();
    assert_none("unnamed std::thread::spawn in so/safety or so/exec (use Builder with a name)", unnamed);
}

// ---- T1: the tray item, both layouts, above Quit; the sink's panel is shared ----
fn balanced(src: &str, open_at: usize) -> String {
    let (mut depth, mut end) = (0i32, open_at);
    for (i, c) in src[open_at..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    end = open_at + i + 1;
                    break;
                }
            }
            _ => {}
        }
    }
    src[open_at..end].to_string()
}

#[test]
fn t1_tray_adds_the_clear_item_above_quit_in_both_layouts_through_the_so_function() {
    let src = no_comment_lines(&read(TRAY));
    assert!(src.contains("clear_menu_item("), "tray.rs must create the item with `so::safety::activity::clear_menu_item(app)`");
    assert!(src.contains("so::safety::activity"), "tray.rs must reach it through `so::safety::activity`");
    assert!(!src.contains("so_clear_activity") && !src.contains("CLEAR_MENU_ID") && !src.contains("Clear activity log"), "no id or text of our own in tray.rs: they live in activity.rs");
    let body = fn_body(&src, "fn build_menu(");
    // the binding: `let <name> = ...clear_menu_item(app)?;`
    let line = body.lines().find(|l| l.contains("clear_menu_item(")).expect("clear_menu_item( inside build_menu");
    let name = line.trim().strip_prefix("let ").and_then(|r| r.split(|c: char| c == ' ' || c == ':' || c == '=').next()).expect("`let <name> = clear_menu_item(...)`").trim_start_matches("mut ").to_string();
    let needle = format!("&{name}");
    let mut arrays = vec![];
    let mut from = 0;
    while let Some(i) = body[from..].find("Menu::with_items(") {
        let open = from + i + "Menu::with_items".len();
        arrays.push(balanced(&body, open));
        from = open;
    }
    assert_eq!(arrays.len(), 2, "two menu layouts (busy, idle) are expected in build_menu");
    for (n, a) in arrays.iter().enumerate() {
        let (quit, clear, settings) = (a.find("&quit_i"), a.find(&needle), a.find("&settings_i"));
        let (quit, clear, settings) = (quit.unwrap_or_else(|| panic!("layout {n}: no &quit_i")), clear.unwrap_or_else(|| panic!("layout {n}: no {needle}")), settings.expect("&settings_i"));
        assert!(settings < clear && clear < quit, "layout {n}: the clear item goes after Settings and above Quit");
        let between = a[clear + needle.len()..quit].replace("&separator()?", "").replace([',', ' ', '\n', '\t'], "");
        assert!(between.is_empty(), "layout {n}: only a separator may sit between the clear item and Quit, got {between:?}");
    }
}

#[test]
fn t1_the_tray_diff_is_small_and_only_adds() {
    require_ref("so-strip-base");
    let n = git_text(&["diff", "--numstat", "so-strip-base", "--", TRAY]);
    let cols: Vec<&str> = n.split_whitespace().collect();
    assert!(cols.len() >= 3, "tray.rs must differ from so-strip-base (it gains the clear item)");
    let (add, del): (u32, u32) = (cols[0].parse().unwrap_or(999), cols[1].parse().unwrap_or(999));
    assert!(add >= 2 && add <= 12, "tray.rs adds ~5 lines (plan FQ2), got +{add}");
    assert!(del <= 2, "tray.rs should only add lines, got -{del}");
}

// ---- X1: core files and Cargo files ----
#[test]
fn x1_the_only_core_file_changed_since_step_6_is_tray_rs() {
    require_ref(STEP6);
    let mut changed: Vec<String> = git_text(&["diff", "--name-only", "--diff-filter=ACDMR", STEP6, "--", "desktop/src-tauri/src", "desktop/src", "desktop/src-tauri/Cargo.toml", "desktop/package.json"]).lines().map(String::from).collect();
    changed.extend(git_text(&["ls-files", "--others", "--exclude-standard", "--", "desktop/src-tauri/src", "desktop/src", "desktop/src-tauri/Cargo.toml"]).lines().map(String::from));
    let mut core: Vec<String> = changed.into_iter().filter(|f| !f.starts_with("desktop/src-tauri/src/so/") && !f.starts_with("desktop/src/so/")).collect();
    core.sort();
    core.dedup();
    assert_eq!(core, vec![TRAY.to_string()], "core files changed since {STEP6} (Y7 passed: no lib.rs arm; only tray.rs, FQ2)");
}

#[test]
fn x1_gate_9_core_list_is_the_fifteen_known_files_plus_tray_rs_and_under_1500_lines() {
    require_ref("so-strip-base");
    let o = Command::new("bash").args(["scripts/fork-size.sh", "--base", "so-strip-base"]).current_dir(root()).output().expect("run fork-size.sh");
    let out = String::from_utf8_lossy(&o.stdout).to_string(); // 15 + tray.rs: tray.rs is in fork-size.sh's APPROVED_BREACH list (7a FQ2), so the script now passes on its own
    assert!(o.status.success(), "gate 9 must PASS on its own with the approved-breach list (no MAX_FILES slack)\n{out}");
    assert!(out.contains("files modified: 15 + 1 approved (tray.rs, 7a FQ2)"), "the breach is printed, not hidden\n{out}");
    assert!(out.contains("GATE 9: PASS"), "{out}");
    let mut files: Vec<String> = out.lines().filter(|l| l.contains(" +  ") && l.contains(" -  ")).filter_map(|l| l.split_whitespace().last().map(String::from)).collect();
    files.sort();
    let mut want: Vec<String> = [
        "desktop/src-tauri/Cargo.toml", "desktop/src-tauri/src/catalog/mod.rs", "desktop/src-tauri/src/commands/mod.rs", "desktop/src-tauri/src/lib.rs",
        "desktop/src-tauri/src/managers/model.rs", "desktop/src-tauri/src/managers/transcription.rs", "desktop/src-tauri/src/settings.rs",
        "desktop/src-tauri/src/shortcut/handy_keys.rs", "desktop/src/App.tsx", "desktop/src/bindings.ts", "desktop/src/components/Sidebar.tsx",
        "desktop/src/components/onboarding/OnboardingFlow.tsx", "desktop/src/components/onboarding/onboardingStore.ts", "desktop/src/hooks/useLanguageDetector.ts",
        "desktop/src/stores/modelStore.ts", TRAY,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    want.sort();
    assert_eq!(files, want, "gate 9 list (fork-size.sh --base so-strip-base): the 15 known core files + tray.rs = 16 (founder-approved breach FQ2)\n{out}");
    let added: u32 = out.lines().find_map(|l| l.strip_prefix("added lines:")).and_then(|r| r.split_whitespace().next()).and_then(|n| n.parse().ok()).expect("added lines line");
    assert!(added < 1500, "added lines {added} (limit 1500)");
}

#[test]
fn x1_cargo_toml_is_identical_and_cargo_lock_differs_only_by_the_approved_audit_bump_vs_the_branch_base() {
    require_ref(BRANCH_BASE);
    let same = git(&["diff", "--quiet", BRANCH_BASE, "--", "desktop/src-tauri/Cargo.toml"]);
    assert!(same.status.success(), "desktop/src-tauri/Cargo.toml differs from the branch base {BRANCH_BASE}");
    let old = git_text(&["show", &format!("{BRANCH_BASE}:desktop/src-tauri/Cargo.lock")]);
    let new = read("desktop/src-tauri/Cargo.lock");
    let (removed, added) = lock_allow::diff_outside_approved_strict(&old, &new);
    assert!(removed.is_empty() && added.is_empty(), "Cargo.lock differs from {BRANCH_BASE} beyond the approved audit bump (01cd8b1: cookie/url/form_urlencoded; 2026-12-08: serde_json 1.0.157): removed {removed:?}, added {added:?}");
    assert_eq!(lock_allow::top_level(&old), lock_allow::top_level(&new));
}

// ---- X8, X9: the extension and the Tauri surface did not widen in 7a ----
#[test]
fn x8_extension_manifest_permissions_are_unchanged_since_step_6() {
    require_ref(STEP6);
    let old: serde_json::Value = serde_json::from_str(&git_text(&["show", &format!("{STEP6}:chrome-extension/manifest.json")])).expect("step-6 manifest is JSON");
    let new: serde_json::Value = serde_json::from_str(&read("chrome-extension/manifest.json")).expect("manifest is JSON");
    for k in ["permissions", "host_permissions", "optional_permissions", "optional_host_permissions", "content_scripts", "content_security_policy", "externally_connectable", "web_accessible_resources", "background", "key"] {
        assert_eq!(old.get(k), new.get(k), "manifest `{k}` changed since {STEP6}");
    }
    assert_eq!(old, new, "the manifest differs from {STEP6} (7a changes no manifest key)");
}

#[test]
fn x9_csp_capabilities_permissions_and_command_count_are_unchanged_since_step_6() {
    require_ref(STEP6);
    let old: serde_json::Value = serde_json::from_str(&git_text(&["show", &format!("{STEP6}:desktop/src-tauri/tauri.conf.json")])).expect("json");
    let new: serde_json::Value = serde_json::from_str(&read("desktop/src-tauri/tauri.conf.json")).expect("json");
    assert_eq!(old["app"]["security"], new["app"]["security"], "app.security (CSP, isolation) changed since {STEP6}");
    let d = git(&["diff", "--quiet", STEP6, "--", "desktop/src-tauri/capabilities", "desktop/src-tauri/permissions", "desktop/src-isolation"]);
    assert!(d.status.success(), "capabilities / permissions / isolation page changed since {STEP6}");
    let count = |text: &str| text.matches("tauri::command").count();
    let old_n: usize = git_text(&["grep", "-h", "tauri::command", STEP6, "--", "desktop/src-tauri/src"]).lines().map(|l| count(l)).sum();
    let mut files = vec![];
    walk(&p("desktop/src-tauri/src"), &mut files);
    let new_n: usize = files.iter().filter(|f| f.extension().is_some_and(|x| x == "rs")).map(|f| count(&fs::read_to_string(f).unwrap_or_default())).sum();
    assert_eq!(old_n, new_n, "a Tauri command was added or removed since {STEP6} (7a adds none)");
}

// ---- S3 (round 4): fork-size.sh has no MAX_FILES slack; only the listed approved breach is not counted ----
#[test]
fn x1c_fork_size_counts_fifteen_plus_the_listed_breach_and_fails_any_unlisted_extra_file() {
    let script = read("scripts/fork-size.sh");
    assert!(script.contains("MAX_FILES=15\n"), "MAX_FILES must be 15");
    assert!(script.contains("APPROVED_BREACH=(\"desktop/src-tauri/src/tray.rs:7a-FQ2\")"), "the one approved breach is listed with its decision id");
    let tmp = std::env::temp_dir().join(format!("fork-size-r4-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let w = |rel: &str, body: &str| {
        let f = tmp.join(rel);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(f, body).unwrap();
    };
    let git = |args: &[&str]| {
        let o = Command::new("git").args(args).current_dir(&tmp).output().unwrap();
        assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    };
    let run = || {
        let o = Command::new("bash").args(["scripts/fork-size.sh", "--base", "base"]).current_dir(&tmp).output().unwrap();
        (o.status.success(), String::from_utf8_lossy(&o.stdout).to_string())
    };
    fs::create_dir_all(tmp.join("scripts")).unwrap();
    fs::write(tmp.join("scripts/fork-size.sh"), script).unwrap();
    fs::write(tmp.join("scripts/fork-size-exclude.txt"), "# none\n").unwrap();
    let core: Vec<String> = (0..16).map(|i| format!("desktop/src-tauri/src/core{i}.rs")).collect();
    for f in core.iter().chain([&TRAY.to_string()]) {
        w(f, "a\n");
    }
    git(&["init", "-q"]);
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "add", "-A"]);
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "base"]);
    git(&["tag", "base"]);
    // 15 core files + tray.rs: passes, and says so
    for f in core.iter().take(15).chain([&TRAY.to_string()]) {
        w(f, "a\nb\n");
    }
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qam", "15 + tray"]);
    let (ok, out) = run();
    assert!(ok && out.contains("files modified: 15 + 1 approved (tray.rs, 7a FQ2)") && out.contains("GATE 9: PASS"), "{out}");
    // a 16th unlisted core file: fails
    w(&core[15], "a\nb\n");
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qam", "16th core file"]);
    let (ok, out) = run();
    let _ = fs::remove_dir_all(&tmp);
    assert!(!ok && out.contains("GATE 9: FAIL"), "an unlisted 16th file must fail the gate: {out}");
}

// ---- increment 5: cal_open retired, JOB_TICK gone, the new extension pieces exist (plan E1, E4, E5, L1) ----
const EXT_DIR: &str = "chrome-extension";
/// Non-comment lines of every .js file of the extension (lib/ and sw.js).
fn ext_js_code() -> Vec<(String, usize, String)> {
    let mut out = vec![];
    for f in files_under(EXT_DIR, &["js"]) {
        for (i, l) in fs::read_to_string(&f).unwrap_or_default().lines().enumerate() {
            if !is_comment(l) {
                out.push((relp(&f), i + 1, l.to_string()));
            }
        }
    }
    out
}

#[test]
fn i5_scanners_can_fail() {
    assert!(!ext_js_code().is_empty() && ext_js_code().iter().any(|(f, _, _)| f.ends_with("lib/tasks.js")), "the extension scan sees lib/tasks.js");
    let code = vec![("x.js".to_string(), 1usize, "if (op === \"cal_open\") {}".to_string())];
    assert_eq!(hits(code, &["cal_open"]).len(), 1);
    assert!(p("desktop/src-tauri/src/so/safety/risk.rs").is_file());
}

#[test]
fn i5_cal_open_is_retired_in_rust_and_in_the_extension() {
    let rust = hits(so_code(), &["CalendarOpen", "CalOpen", "cal_open"]);
    assert_none("`CalendarOpen` / `Command::CalOpen` / \"cal_open\" in shipped Rust (plan: retire at increment 5)", rust);
    let ext = hits(ext_js_code(), &["cal_open"]);
    assert_none("\"cal_open\" in the extension (cmd.js must answer bad_cmd for it)", ext);
}

#[test]
fn i5_op_code_7_stays_retired_and_the_other_codes_are_unchanged() {
    let src = fs::read_to_string(p("desktop/src-tauri/src/so/safety/risk.rs")).unwrap();
    let body = fn_body(&src, "pub fn op_code(");
    assert!(!body.contains("=> 7"), "no op may take the retired code 7: {body}");
    for (op, n) in [("AppOpen", 1), ("AppSwitch", 2), ("MediaKey", 3), ("YoutubePlay", 4), ("DocsOpen", 5), ("DocsPaste", 6), ("CalendarSave", 8), ("OpenUrl", 9), ("WebSearch", 10), ("DocsDraft", 11)] {
        assert!(body.contains(&format!("OpKind::{op} => {n},")), "OpKind::{op} must keep log code {n}");
    }
}

#[test]
fn i5_job_tick_is_gone_and_the_new_constants_and_functions_exist() {
    assert_none("JOB_TICK in the extension (E4: no standing timer while the lockdown is pending)", hits(ext_js_code(), &["JOB_TICK"]));
    let cfg = read("chrome-extension/lib/config.js");
    assert!(cfg.lines().any(|l| l.starts_with("export const CAL_SAVE_WAIT") && l.contains("10000")), "config.js: CAL_SAVE_WAIT = 10000");
    assert!(cfg.lines().any(|l| l.starts_with("export const DOCS_READY")), "config.js: DOCS_READY");
    let page = read("chrome-extension/lib/page.js");
    for f in ["export function calClick(", "export function docsReady("] {
        assert!(page.contains(f), "page.js must contain `{f}`");
    }
    let cmd = read("chrome-extension/lib/cmd.js");
    assert!(cmd.contains("cal_save") && cmd.contains("docs_check"), "cmd.js parses cal_save and docs_check");
    let proto = read("chrome-extension/lib/protocol.js");
    assert!(proto.contains("saved:") && proto.contains("not_front:"), "protocol.js R has saved and not_front");
    let tasks = read("chrome-extension/lib/tasks.js");
    assert!(tasks.contains("docs_check") && tasks.contains("cal_save"), "tasks.js runs docs_check and cal_save");
}
