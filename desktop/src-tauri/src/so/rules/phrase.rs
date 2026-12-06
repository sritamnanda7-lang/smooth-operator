// SPDX-License-Identifier: FSL-1.1-MIT
//! Normalising and the fixed phrase table. Pure functions (same input, same output, no side effects).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKey {
    PlayPause,
    Next,
    Previous,
}

/// `String` = the normalised app name X.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FastCommand {
    Media(MediaKey),
    Open(String),
    SwitchTo(String),
    /// 7a: stop, stop it, stop that, cancel, cancel that (the sink hands it to `Controls::stop`).
    Stop,
}

pub const MAX_APP_WORDS: usize = 5;
pub const MAX_APP_CHARS: usize = 40;

const PLAY_PAUSE: &[&str] = &["play", "resume", "play music", "resume music", "pause", "pause music", "pause the music"];
const NEXT: &[&str] = &["next", "next track", "next song", "skip", "skip song", "skip track", "skip this song"];
const STOP: &[&str] = &["stop", "stop it", "stop that", "cancel", "cancel that"];
const PREVIOUS: &[&str] = &["previous", "previous track", "previous song", "last track", "last song"];

/// Same cleaning for spoken text and app names: lowercase; `&` becomes "and"; every character that is
/// not a letter, digit or space becomes a space; spaces collapse and are trimmed; then one leading and
/// one trailing "please" word is dropped.
pub fn normalise(text: &str) -> String {
    // One pass, one allocation: it runs once per installed app when matching.
    let mut out = String::with_capacity(text.len() + 8);
    let mut gap = false; // a separator is waiting to be written before the next letter
    let put = |out: &mut String, gap: &mut bool, c: char| {
        if *gap && !out.is_empty() {
            out.push(' ');
        }
        *gap = false;
        out.push(c);
    };
    for c in text.chars() {
        if c == '&' {
            gap = true;
            for a in "and".chars() {
                put(&mut out, &mut gap, a);
            }
            gap = true;
        } else if c.is_alphanumeric() {
            for l in c.to_lowercase() {
                put(&mut out, &mut gap, l);
            }
        } else {
            gap = true;
        }
    }
    let mut s = out.as_str();
    if let Some(rest) = s.strip_prefix("please") {
        if rest.is_empty() {
            s = "";
        } else if let Some(rest) = rest.strip_prefix(' ') {
            s = rest;
        }
    }
    if let Some(rest) = s.strip_suffix("please") {
        if rest.is_empty() {
            s = "";
        } else if let Some(rest) = rest.strip_suffix(' ') {
            s = rest;
        }
    }
    s.to_string()
}

/// The whole normalised text must equal a table row, or be `open X` / `switch to X` with X of 1 to
/// `MAX_APP_WORDS` words and at most `MAX_APP_CHARS` characters. No partial or fuzzy match.
pub fn match_command(text: &str) -> Option<FastCommand> {
    let n = normalise(text);
    for (rows, key) in [(PLAY_PAUSE, MediaKey::PlayPause), (NEXT, MediaKey::Next), (PREVIOUS, MediaKey::Previous)] {
        if rows.contains(&n.as_str()) {
            return Some(FastCommand::Media(key));
        }
    }
    if STOP.contains(&n.as_str()) {
        return Some(FastCommand::Stop);
    }
    let app = |x: &str| {
        let words = x.split(' ').count();
        (!x.is_empty() && words <= MAX_APP_WORDS && x.chars().count() <= MAX_APP_CHARS).then(|| x.to_string())
    };
    if let Some(x) = n.strip_prefix("open ") {
        return app(x).map(FastCommand::Open);
    }
    if let Some(x) = n.strip_prefix("switch to ") {
        return app(x).map(FastCommand::SwitchTo);
    }
    None
}
