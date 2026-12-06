// SPDX-License-Identifier: FSL-1.1-MIT
//! Shared by step5_checks.rs (s08) and step6_checks.rs (s07). Not a test target (lives in a subdirectory).
//! The only Cargo.lock version changes the frozen lock checks tolerate. Anything else still fails.
use std::collections::BTreeSet;

/// RUSTSEC-2026-0594 (cookie), RUSTSEC-2026-0592 (url); form_urlencoded rides along with url.
/// Approved 2026-12-06 founder (audit fix): "Update the two libraries".
pub const APPROVED: [(&str, &str, &str); 3] = [("cookie", "0.18.1", "0.18.3"), ("url", "2.5.8", "2.5.9"), ("form_urlencoded", "1.2.2", "1.2.3")];

type Pkg = (String, String, String); // (name, version, checksum or "")

fn pkgs(src: &str) -> BTreeSet<Pkg> {
    let v: toml::Value = toml::from_str(src).expect("Cargo.lock is TOML");
    v["package"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| (x["name"].as_str().unwrap().to_string(), x["version"].as_str().unwrap().to_string(), x.get("checksum").and_then(|c| c.as_str()).unwrap_or("").to_string()))
        .collect()
}

/// Returns (removed, added) as (name, version) after cancelling the approved bumps with `allowed`.
/// A bump cancels only if the old entry (name, from) was removed AND the new entry (name, to) was added.
/// Any checksum change for a package outside the allowlist shows up as removed + added and so is reported.
pub fn diff_outside(old: &str, new: &str, allowed: &[(&str, &str, &str)]) -> (Vec<(String, String)>, Vec<(String, String)>) {
    let (o, n) = (pkgs(old), pkgs(new));
    let mut removed: Vec<Pkg> = o.difference(&n).cloned().collect();
    let mut added: Vec<Pkg> = n.difference(&o).cloned().collect();
    for (name, from, to) in allowed {
        let r = removed.iter().position(|x| x.0 == *name && x.1 == *from);
        let a = added.iter().position(|x| x.0 == *name && x.1 == *to);
        if let (Some(r), Some(a)) = (r, a) {
            removed.remove(r);
            added.remove(a);
        }
    }
    let strip = |v: Vec<Pkg>| v.into_iter().map(|x| (x.0, x.1)).collect();
    (strip(removed), strip(added))
}

/// Production entry: the approved allowlist.
pub fn diff_outside_approved(old: &str, new: &str) -> (Vec<(String, String)>, Vec<(String, String)>) {
    diff_outside(old, new, &APPROVED)
}
