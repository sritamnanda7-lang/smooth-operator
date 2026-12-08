// SPDX-License-Identifier: FSL-1.1-MIT
//! Shared by step5_checks.rs (s08) and step6_checks.rs (s07). Not a test target (lives in a subdirectory).
//! The only Cargo.lock changes the frozen lock checks tolerate. Anything else still fails.
#![allow(dead_code)] // each including test file uses a different subset
use std::collections::BTreeSet;

pub const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";

/// (name, from version, to version, expected source, expected checksum of the new version).
pub type Approved = (&'static str, &'static str, &'static str, &'static str, &'static str);

/// RUSTSEC-2026-0594 (cookie), RUSTSEC-2026-0592 (url); form_urlencoded rides along with url.
/// Approved 2026-12-06 founder (audit fix): "Update the two libraries". Checksums from desktop/src-tauri/Cargo.lock.
/// serde_json 1.0.149 -> 1.0.157: RUSTSEC-2026-0659 / RUSTSEC-2026-0649 (CI audit fails without it), `cargo update -p serde_json`,
/// orchestrator, 2026-12-08 (7a inc 5 fix round). Only version + checksum change; its dependency list is identical.
pub const APPROVED: [Approved; 4] = [
    ("cookie", "0.18.1", "0.18.3", CRATES_IO, "d55f2d6c30eeec7d5c6f98bd4395d4abb1895629eab97ee6522d340623615f8a"),
    ("url", "2.5.8", "2.5.9", CRATES_IO, "f00cd2407bb42c0ef17be88d4cf020f5cceffd121665bac9b8b9493a369b3b1a"),
    ("form_urlencoded", "1.2.2", "1.2.3", CRATES_IO, "afa489199eaffb1211795df1c6236ce1ad0d41a6fa45250add73e3b02420f06e"),
    ("serde_json", "1.0.149", "1.0.157", CRATES_IO, "debc07d7854b58dfc9e9b75c1ed833dbc8fa7e5a1458fc0c7e33d217567eb9cc"),
];

/// (name, version, source or "", checksum or "", sorted dependencies).
type Pkg = (String, String, String, String, Vec<String>);
/// (removed, added) as (name, version).
pub type Diff = (Vec<(String, String)>, Vec<(String, String)>);

fn pkgs(src: &str) -> BTreeSet<Pkg> {
    let v: toml::Value = toml::from_str(src).expect("Cargo.lock is TOML");
    let s = |x: &toml::Value, k: &str| x.get(k).and_then(|c| c.as_str()).unwrap_or("").to_string();
    v["package"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| {
            let mut deps: Vec<String> = x.get("dependencies").and_then(|d| d.as_array()).map(|d| d.iter().map(|e| e.as_str().unwrap_or("").to_string()).collect()).unwrap_or_default();
            deps.sort();
            (s(x, "name"), s(x, "version"), s(x, "source"), s(x, "checksum"), deps)
        })
        .collect()
}

/// The lock's top-level `version` (as text, "" if absent) and its sorted top-level key names.
pub fn top_level(src: &str) -> (String, Vec<String>) {
    let v: toml::Value = toml::from_str(src).expect("Cargo.lock is TOML");
    let t = v.as_table().unwrap();
    (t.get("version").map(|x| x.to_string()).unwrap_or_default(), t.keys().cloned().collect())
}

/// Returns (removed, added) as (name, version) after cancelling the approved bumps with `allowed`.
/// A bump cancels only if the old entry (name, from) was removed AND the new entry (name, to) was added
/// with exactly the expected source and checksum and the same dependencies as the old entry.
/// Any other field change on any package shows up as removed + added and so is reported.
pub fn diff_outside(old: &str, new: &str, allowed: &[Approved]) -> Diff {
    diff_impl(old, new, allowed, true)
}

fn diff_impl(old: &str, new: &str, allowed: &[Approved], with_deps: bool) -> Diff {
    let (mut o, mut n) = (pkgs(old), pkgs(new));
    if !with_deps {
        let blank = |s: BTreeSet<Pkg>| s.into_iter().map(|mut p| { p.4.clear(); p }).collect();
        (o, n) = (blank(o), blank(n));
    }
    let mut removed: Vec<Pkg> = o.difference(&n).cloned().collect();
    let mut added: Vec<Pkg> = n.difference(&o).cloned().collect();
    for (name, from, to, source, sum) in allowed {
        let r = removed.iter().position(|x| x.0 == *name && x.1 == *from);
        let a = r.and_then(|r| added.iter().position(|x| x.0 == *name && x.1 == *to && x.2 == *source && x.3 == *sum && x.4 == removed[r].4));
        if let (Some(r), Some(a)) = (r, a) {
            removed.remove(r);
            added.remove(a);
        }
    }
    let strip = |v: Vec<Pkg>| v.into_iter().map(|x| (x.0, x.1)).collect();
    (strip(removed), strip(added))
}

/// Strict entry (step 6 vs the step-5 lock, which is otherwise frozen): name, version, source, checksum
/// AND dependencies must all match outside the approved bump.
pub fn diff_outside_approved_strict(old: &str, new: &str) -> Diff {
    diff_outside(old, new, &APPROVED)
}

/// Step 5 entry (used by step5_checks.rs s08): that step legitimately adds packages, which changes the dependency
/// lists of existing ones (handy, digest), so dependencies are ignored; name, version, source and checksum are compared.
pub fn diff_outside_approved(old: &str, new: &str) -> Diff {
    diff_impl(old, new, &APPROVED, false)
}
