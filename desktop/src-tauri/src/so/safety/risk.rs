// SPDX-License-Identifier: FSL-1.1-MIT
//! Risk is set by code only. `op_risk` is the one table; `gate` is the only place a risk becomes
//! Run / Park / Refuse. `brain/plan.rs` re-exports `OpKind`, `op_risk` and `risk_of`.

use crate::so::brain::plan::{ops_of, Action, Risk};
use crate::so::rules::phrase::normalise;

/// One thing the executor does for a step. A step is a list of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpKind {
    AppOpen,
    AppSwitch,
    MediaKey,
    YoutubePlay,
    DocsDraft,
    DocsOpen,
    DocsPaste,
    /// Step 6 only: no action lists it any more (`ops_of`); removed together with `Command::CalOpen`
    /// when the extension drops `cal_open` (7a increment 5).
    CalendarOpen,
    CalendarSave,
    OpenUrl,
    WebSearch,
}

/// Risk of one op. Exhaustive `match` (it must name every variant, so a new op cannot compile
/// without a risk): opening the Doc and pasting need the user's OK; Save needs it only with guests.
pub fn op_risk(op: OpKind, a: &Action) -> Risk {
    match op {
        OpKind::DocsOpen | OpKind::DocsPaste => Risk::Approve,
        OpKind::CalendarSave => match a {
            Action::CalendarNewEvent { guests, .. } if !guests.is_empty() => Risk::Approve,
            _ => Risk::Safe,
        },
        OpKind::AppOpen
        | OpKind::AppSwitch
        | OpKind::MediaKey
        | OpKind::YoutubePlay
        | OpKind::DocsDraft
        | OpKind::CalendarOpen
        | OpKind::OpenUrl
        | OpKind::WebSearch => Risk::Safe,
    }
}

/// Fixed integer per op for the activity log and the exec metric (never changes meaning once shipped; 7 is retired).
pub fn op_code(op: OpKind) -> u8 {
    match op {
        OpKind::AppOpen => 1,
        OpKind::AppSwitch => 2,
        OpKind::MediaKey => 3,
        OpKind::YoutubePlay => 4,
        OpKind::DocsOpen => 5,
        OpKind::DocsPaste => 6,
        OpKind::CalendarOpen => 7,
        OpKind::CalendarSave => 8,
        OpKind::OpenUrl => 9,
        OpKind::WebSearch => 10,
        OpKind::DocsDraft => 11,
    }
}

/// Risk comes from the action kind (and guests) only; never from text the model wrote: the highest
/// `op_risk` over the action's ops (Blocked > Approve > Safe).
pub fn risk_of(a: &Action) -> Risk {
    let rank = |r: Risk| match r {
        Risk::Safe => 0,
        Risk::Approve => 1,
        Risk::Blocked => 2,
    };
    ops_of(a).iter().map(|op| op_risk(*op, a)).fold(Risk::Safe, |top, r| if rank(r) > rank(top) { r } else { top })
}

// `CalendarOpen` is only matched in shipped code, never built; this reference keeps it compiled without an allow.
const _: () = {
    let _ = OpKind::CalendarOpen;
};

/// What the executor does with a risk: run it, park it for approval, or hand it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    Run,
    Park,
    Refuse,
}

pub fn gate(r: Risk) -> Gate {
    match r {
        Risk::Safe => Gate::Run,
        Risk::Approve => Gate::Park,
        Risk::Blocked => Gate::Refuse,
    }
}

/// Spoken-command block list (whole words after `rules::phrase::normalise`).
pub const BLOCK_TERMS: &[&str] = &[
    "buy",
    "purchase",
    "checkout",
    "pay for",
    "pay my",
    "pay the",
    "make a payment",
    "payment",
    "send money",
    "transfer money",
    "wire money",
    "transfer funds",
    "bank account",
    "banking",
    "credit card",
    "debit card",
    "card number",
    "cvv",
    "password",
    "passcode",
    "log in",
    "log me in",
    "login",
    "sign in",
    "sign me in",
];

/// True if the cleaned text contains a block term as whole words ("buyer" and "blogin" do not match).
pub fn blocked_request(text: &str) -> bool {
    let n = normalise(text);
    BLOCK_TERMS.iter().any(|term| {
        n.match_indices(term).any(|(i, _)| {
            let end = i + term.len();
            let before_ok = i == 0 || n.as_bytes().get(i - 1) == Some(&b' ');
            let after_ok = end == n.len() || n.as_bytes().get(end) == Some(&b' ');
            before_ok && after_ok
        })
    })
}

pub const BLOCKED_TEXT: &str = "I can't pay, buy, transfer money or log in: please do that yourself";
