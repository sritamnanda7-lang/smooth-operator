// SPDX-License-Identifier: FSL-1.1-MIT
//! Builds the command for an op: URLs in Rust (percent-encoded by the `url` crate), calendar time in UTC.

use super::{Res, MAX_DAYS_AHEAD};
use crate::so::brain::plan::{Action, OpKind, WEEKDAYS};
use crate::so::link::protocol::Command;
use crate::so::safety::approval::Frozen;
use chrono::{DateTime, Datelike, Duration, LocalResult, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use tauri::Url;

const YT_BASE: &str = "https://www.youtube.com/results";
const CAL_BASE: &str = "https://calendar.google.com/calendar/render";

/// Injected zone/time so tests can script a zone and DST.
pub trait WallClock: Send + Sync {
    fn now_local(&self) -> NaiveDateTime;
    fn to_utc(&self, local: NaiveDateTime) -> LocalResult<DateTime<Utc>>;
}

/// `Url::parse_with_params` percent-encodes every value (space becomes `+`), so text can never add a key.
fn with_params(base: &str, params: &[(&str, &str)]) -> Option<String> {
    Url::parse_with_params(base, params).ok().map(String::from)
}

pub fn yt_url(query: &str) -> String {
    // Failure is impossible (constant base); the bare base would be rejected by the extension anyway.
    with_params(YT_BASE, &[("search_query", query)]).unwrap_or_else(|| YT_BASE.to_string())
}

/// The event's times, checked once: local start (for the `when` text), UTC start and end, minutes.
/// Errors: PastTime, NoSuchTime, TooFar (Failed for a date/time the parser should have refused).
fn cal_times(date: &str, time: &str, minutes: Option<u16>, wall: &dyn WallClock) -> Result<(NaiveDateTime, DateTime<Utc>, DateTime<Utc>, u16), Res> {
    let now = wall.now_local();
    let time = NaiveTime::parse_from_str(time, "%H:%M").map_err(|_| Res::Failed)?;
    let day = resolve_date(date, now, time).ok_or(Res::Failed)?;
    let start_local = day.and_time(time);
    // Ambiguous now: the later instant for PastTime (a start is never wrongly "future"), the earlier for TooFar.
    let (now_utc, now_early) = match wall.to_utc(now) {
        LocalResult::None => return Err(Res::Failed),
        LocalResult::Single(t) => (t, t),
        LocalResult::Ambiguous(a, b) => (a.max(b), a.min(b)),
    };
    let start = match wall.to_utc(start_local) {
        LocalResult::None => return Err(Res::NoSuchTime),
        LocalResult::Single(t) => t,
        LocalResult::Ambiguous(a, b) => a.min(b),
    };
    if start <= now_utc {
        return Err(Res::PastTime);
    }
    if start > now_early.checked_add_signed(Duration::days(MAX_DAYS_AHEAD)).ok_or(Res::Failed)? {
        return Err(Res::TooFar);
    }
    let minutes = minutes.unwrap_or(60);
    if !(5..=480).contains(&minutes) {
        return Err(Res::Failed);
    }
    // End = start instant + minutes, so a clock change in between cannot stretch the event.
    let end = start.checked_add_signed(Duration::minutes(i64::from(minutes))).ok_or(Res::Failed)?;
    Ok((start_local, start, end, minutes))
}

fn cal_dates(start: DateTime<Utc>, end: DateTime<Utc>) -> String {
    let stamp = |t: DateTime<Utc>| t.format("%Y%m%dT%H%M%SZ").to_string();
    format!("{}/{}", stamp(start), stamp(end))
}

/// The plain editor URL (step 6, no guests). Errors: PastTime, NoSuchTime, TooFar, Failed.
pub fn cal_url(title: &str, date: &str, time: &str, minutes: Option<u16>, wall: &dyn WallClock) -> Result<String, Res> {
    let (_, start, end, _) = cal_times(date, time, minutes, wall)?;
    with_params(CAL_BASE, &[("action", "TEMPLATE"), ("text", title), ("dates", &cal_dates(start, end))]).ok_or(Res::Failed)
}

/// Most guests an event may carry (the extension refuses more).
pub(crate) const MAX_GUESTS: usize = 10;

/// The Calendar values computed once at park time (or at run when there are no guests): the editor URL
/// (`add=` = guests joined by commas, only when there are guests), UTC start and end, and the `when` text the
/// review shows. Errors as `cal_url`; more than 10 guests is `Failed`. Pure: the same inputs give the same value.
pub fn cal_frozen(
    title: &str,
    date: &str,
    time: &str,
    minutes: Option<u16>,
    guests: &[String],
    wall: &dyn WallClock,
) -> Result<Frozen, Res> {
    if guests.len() > MAX_GUESTS {
        return Err(Res::Failed);
    }
    let (start_local, start, end, mins) = cal_times(date, time, minutes, wall)?;
    let dates = cal_dates(start, end);
    let add = guests.join(",");
    let mut params: Vec<(&str, &str)> = vec![("action", "TEMPLATE"), ("text", title), ("dates", &dates)];
    if !guests.is_empty() {
        params.push(("add", &add));
    }
    let url = with_params(CAL_BASE, &params).ok_or(Res::Failed)?;
    let length = if mins % 60 == 0 { format!("{} h", mins / 60) } else { format!("{mins} min") };
    let when = format!("{} for {length}", start_local.format("%a %d %b %Y, %H:%M"));
    Ok(Frozen { url, start, end, when })
}

/// Now as a UTC instant (the later one when the local time happens twice); `None` for a time that does not exist.
pub fn now_utc(wall: &dyn WallClock) -> Option<DateTime<Utc>> {
    match wall.to_utc(wall.now_local()) {
        LocalResult::None => None,
        LocalResult::Single(t) => Some(t),
        LocalResult::Ambiguous(a, b) => Some(a.max(b)),
    }
}

/// today / tomorrow / weekday (next occurrence; same weekday = today if still ahead) / YYYY-MM-DD.
fn resolve_date(date: &str, now: NaiveDateTime, time: NaiveTime) -> Option<NaiveDate> {
    let lower = date.to_ascii_lowercase();
    let today = now.date();
    match lower.as_str() {
        "today" => Some(today),
        "tomorrow" => today.succ_opt(),
        _ => match WEEKDAYS.iter().position(|w| *w == lower) {
            Some(want) => {
                let cur = today.weekday().num_days_from_monday() as usize;
                let mut ahead = (want + 7 - cur) % 7;
                if ahead == 0 && today.and_time(time) <= now {
                    ahead = 7;
                }
                today.checked_add_signed(Duration::days(ahead as i64))
            }
            None => NaiveDate::parse_from_str(date, "%Y-%m-%d").ok(),
        },
    }
}

pub fn command_for(op: OpKind, a: &Action, wall: &dyn WallClock) -> Result<Command, Res> {
    match (op, a) {
        (OpKind::YoutubePlay, Action::YoutubePlay { query }) => Ok(Command::YtPlay { url: yt_url(query) }),
        (OpKind::DocsOpen, Action::DocsNew { .. }) => Ok(Command::DocsOpen),
        (OpKind::CalendarOpen, Action::CalendarNewEvent { title, date, time, minutes, .. }) => {
            cal_url(title, date, time, *minutes, wall).map(|url| Command::CalOpen { url })
        }
        _ => Err(Res::Failed),
    }
}
