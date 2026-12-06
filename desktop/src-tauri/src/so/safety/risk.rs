// SPDX-License-Identifier: FSL-1.1-MIT
//! Risk is set by code only. `op_risk` is the one table; `gate` is the only place a risk becomes
//! Run / Park / Refuse. `brain/plan.rs` re-exports `OpKind`, `op_risk` and `risk_of`.
//! 7a stub: `OpKind::CalendarOpen` and the step-6 `op_risk`/`risk_of` bodies stay until the tests move.

#![allow(dead_code)] // 7a stub: wired in later increments; remove when implemented

use crate::so::brain::plan::{Action, Risk};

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
    /// Step 6 only: retired by 7a (the plan's list has no `CalendarOpen`).
    CalendarOpen,
    CalendarSave,
    OpenUrl,
    WebSearch,
}

/// Risk of one op. Exhaustive `match`: a new op cannot compile without a risk.
/// (Stub: still the step-6 table; 7a makes DocsOpen Approve.)
pub fn op_risk(op: OpKind, a: &Action) -> Risk {
    match op {
        OpKind::DocsPaste => Risk::Approve,
        OpKind::CalendarSave => risk_of(a),
        OpKind::AppOpen
        | OpKind::AppSwitch
        | OpKind::MediaKey
        | OpKind::YoutubePlay
        | OpKind::DocsDraft
        | OpKind::DocsOpen
        | OpKind::CalendarOpen
        | OpKind::OpenUrl
        | OpKind::WebSearch => Risk::Safe,
    }
}

/// Risk comes from the action kind (and guests) only; never from text the model wrote.
/// (Stub: the step-6 body. 7a: the highest `op_risk` over `ops_of(a)`.)
pub fn risk_of(a: &Action) -> Risk {
    match a {
        Action::DocsNew { .. } => Risk::Approve,
        Action::CalendarNewEvent { guests, .. } if !guests.is_empty() => Risk::Approve,
        Action::OpenApp { .. }
        | Action::SwitchApp { .. }
        | Action::Media { .. }
        | Action::OpenUrl { .. }
        | Action::WebSearch { .. }
        | Action::YoutubePlay { .. }
        | Action::CalendarNewEvent { .. } => Risk::Safe,
    }
}

/// What the executor does with a risk: run it, park it for approval, or hand it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    Run,
    Park,
    Refuse,
}

pub fn gate(_r: Risk) -> Gate {
    todo!("7a stub")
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

pub fn blocked_request(_text: &str) -> bool {
    todo!("7a stub")
}

pub const BLOCKED_TEXT: &str = "I can't pay, buy, transfer money or log in: please do that yourself";
