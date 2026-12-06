// SPDX-License-Identifier: FSL-1.1-MIT
//! The pipeline: limits, key read, request, retry, parse, risk, render. Implements `SlowRouter`.
//! Every outcome is logged as integers only (`metrics.rs`); panel texts are fixed (no provider text).

use super::config::valid_model;
use super::draft::{draft_format, writer_request, DraftError, DRAFT_TOTAL};
use super::http::{with_retry, with_retry_until, RETRY};
use super::keys::{ApiKey, KeyError, KeyStore};
use super::metrics;
use super::plan::{self, action_code, BrainOutput, Reject, Step};
use super::prompt::{self, MAX_TRANSCRIPT_CHARS};
use super::provider::{Provider, ProviderError, ProviderId, PROVIDERS};
use crate::so::hotkey::watcher::Clock;
use crate::so::panel::{Kind, Line};
use crate::so::rules::{Reply, SlowRouter};
use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct BrainChoice {
    pub provider: ProviderId,
    pub model: String,
}

pub struct Limits {
    pub max_in_flight: u32,
    pub max_per_hour: u32,
}

pub const MIN_WORDS: usize = 2;
pub const PLAN_SECS: u64 = 12;
pub const ERROR_SECS: u64 = 6;

const HOUR: Duration = Duration::from_secs(3600);

const TOO_LONG_TEXT: &str = "Too long: say a shorter command";
const NO_KEY_TEXT: &str = "AI not set up: Settings → General → AI";
const OFFLINE_TEXT: &str = "No internet: the AI can't be reached";
const TIMEOUT_TEXT: &str = "The AI took too long: try again";
const BAD_REPLY_TEXT: &str = "The AI's reply wasn't usable: try again";
const HOUR_LIMIT_TEXT: &str = "AI limit for this hour reached";
const IN_FLIGHT_TEXT: &str = "Still thinking about the last one";
const KEYCHAIN_TEXT: &str = "Can't read the AI key from Keychain";
/// FQ14: the Keychain "Allow access" dialog is probably still open.
const KEYCHAIN_WAIT_TEXT: &str = "Allow Keychain access in the dialog, then try again";
const FAILED_TEXT: &str = "AI request failed: model or settings problem";

/// Calls in flight and the start times of calls in the last hour (the spend guard).
struct State {
    in_flight: u32,
    starts: VecDeque<Instant>,
}

pub struct Brain {
    providers: Vec<Arc<dyn Provider>>,
    keys: Arc<dyn KeyStore>,
    choice: Arc<dyn Fn() -> BrainChoice + Send + Sync>,
    clock: Arc<dyn Clock>,
    sleep: Arc<dyn Fn(Duration) + Send + Sync>,
    limits: Limits,
    state: Mutex<State>,
}

/// Gives the in-flight slot back when dropped, also when the call panics.
struct Slot<'a>(&'a Mutex<State>);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        s.in_flight = s.in_flight.saturating_sub(1);
    }
}

/// Why `admit` said no.
enum Refusal {
    InFlight,
    Hour,
}

impl Refusal {
    fn outcome(&self) -> Outcome {
        Outcome::warn(11, match self {
            Refusal::InFlight => IN_FLIGHT_TEXT,
            Refusal::Hour => HOUR_LIMIT_TEXT,
        })
    }
}

/// What one call ended in, before it is turned into a panel reply and a log line.
struct Outcome {
    code: u8,
    lines: Vec<Line>,
    hold: u64,
    steps: u8,
    http: u16,
    reject: u8,
    actions: Vec<u8>,
    /// The parsed steps (risk set by code); empty unless the reply was a plan.
    plan: Vec<Step>,
}

impl Outcome {
    fn warn(code: u8, text: &str) -> Outcome {
        Outcome { code, lines: vec![Line::new(text, Kind::Warn)], hold: ERROR_SECS, steps: 0, http: 0, reject: 0, actions: Vec::new(), plan: Vec::new() }
    }
}

fn provider_code(p: ProviderId) -> u8 {
    match p {
        ProviderId::Claude => 1,
        ProviderId::Gemini => 2,
    }
}

fn label(p: ProviderId) -> &'static str {
    PROVIDERS.iter().find(|i| i.id == p).map_or("The AI", |i| i.label)
}

impl Brain {
    pub fn new(
        providers: Vec<Arc<dyn Provider>>,
        keys: Arc<dyn KeyStore>,
        choice: Arc<dyn Fn() -> BrainChoice + Send + Sync>,
        clock: Arc<dyn Clock>,
        sleep: Arc<dyn Fn(Duration) + Send + Sync>,
        limits: Limits,
    ) -> Self {
        Brain { providers, keys, choice, clock, sleep, limits, state: Mutex::new(State { in_flight: 0, starts: VecDeque::new() }) }
    }

    /// Checks both limits and, if there is room, takes a slot and records the start time.
    fn admit(&self) -> Result<Slot<'_>, Refusal> {
        let now = self.clock.now();
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while s.starts.front().is_some_and(|t| now.saturating_duration_since(*t) >= HOUR) {
            s.starts.pop_front();
        }
        if s.in_flight >= self.limits.max_in_flight {
            return Err(Refusal::InFlight);
        }
        if s.starts.len() >= self.limits.max_per_hour as usize {
            return Err(Refusal::Hour);
        }
        s.in_flight += 1;
        s.starts.push_back(now);
        Ok(Slot(&self.state))
    }

    /// Steps 3 to 7 of the pipeline for one admitted call.
    fn run(&self, text: &str) -> (Outcome, u8) {
        let choice = (self.choice)();
        let p = choice.provider;
        let pcode = provider_code(p);
        let default_model = PROVIDERS.iter().find(|i| i.id == p).map_or("", |i| i.default_model);
        let model = if valid_model(&choice.model) { choice.model.as_str() } else { default_model };
        let secret: ApiKey = match self.keys.get(p) {
            Ok(Some(k)) => k,
            Ok(None) => return (Outcome::warn(3, NO_KEY_TEXT), pcode),
            Err(KeyError::Waiting) => return (Outcome::warn(16, KEYCHAIN_WAIT_TEXT), pcode),
            Err(_) => return (Outcome::warn(13, KEYCHAIN_TEXT), pcode),
        };
        let Some(provider) = self.providers.iter().find(|x| x.id() == p) else {
            return (Outcome::warn(14, FAILED_TEXT), pcode);
        };
        let req = prompt::request(text);
        let asked = with_retry(&RETRY, &*self.sleep, || provider.ask(&req, model, &secret));
        drop(secret);
        let raw = match asked {
            Ok(raw) => raw,
            Err(e) => return (self.error_outcome(p, &e), pcode),
        };
        (self.reply_outcome(&raw), pcode)
    }

    /// One plain-text call for the Docs writer (7a). It takes the same in-flight slot and hourly count as a plan
    /// call, reads the key from the same store, and may retry a 5xx or 429 only while the 35 s total allows.
    /// Nothing is logged here: draft text and topic never reach a log.
    pub(super) fn draft_text(&self, topic: &str, words: u16) -> Result<String, DraftError> {
        let _slot = self.admit().map_err(|r| match r {
            Refusal::InFlight => DraftError::Busy,
            Refusal::Hour => DraftError::Limit,
        })?;
        let deadline = self.clock.now() + DRAFT_TOTAL;
        let choice = (self.choice)();
        let p = choice.provider;
        let default_model = PROVIDERS.iter().find(|i| i.id == p).map_or("", |i| i.default_model);
        let model = if valid_model(&choice.model) { choice.model.as_str() } else { default_model };
        let secret: ApiKey = match self.keys.get(p) {
            Ok(Some(k)) => k,
            Ok(None) => return Err(DraftError::NoKey),
            Err(_) => return Err(DraftError::Keychain),
        };
        let provider = self.providers.iter().find(|x| x.id() == p).ok_or(DraftError::Failed)?;
        let req = writer_request(topic, words, draft_format(words));
        let now = || self.clock.now();
        let asked = with_retry_until(&RETRY, &*self.sleep, &now, deadline, || provider.ask(&req, model, &secret));
        drop(secret);
        asked.map_err(|e| match e {
            ProviderError::KeyInvalid => DraftError::KeyInvalid,
            ProviderError::Offline => DraftError::Offline,
            ProviderError::Timeout => DraftError::Timeout,
            ProviderError::BadReply | ProviderError::TooLarge => DraftError::BadReply,
            // Everything else is "the AI request failed": a model or settings problem the user cannot fix from
            // the panel, so it has one fixed text (the same line the plan call shows for these).
            ProviderError::Server(_)
            | ProviderError::RateLimited { .. }
            | ProviderError::SpendLimit
            | ProviderError::Forbidden
            | ProviderError::NotFound
            | ProviderError::BadRequest(_) => DraftError::Failed,
        })
    }

    fn error_outcome(&self, p: ProviderId, e: &ProviderError) -> Outcome {
        let name = label(p);
        let mut o = match e {
            ProviderError::Offline => Outcome::warn(4, OFFLINE_TEXT),
            ProviderError::Timeout => Outcome::warn(5, TIMEOUT_TEXT),
            ProviderError::KeyInvalid => Outcome::warn(6, &format!("{name} rejected the key: check Settings → General → AI")),
            ProviderError::RateLimited { .. } => Outcome::warn(7, &format!("{name} is busy: try again in a minute")),
            ProviderError::Server(_) => Outcome::warn(8, &format!("{name} is having problems: try again later")),
            ProviderError::BadReply | ProviderError::TooLarge => Outcome::warn(9, BAD_REPLY_TEXT),
            ProviderError::SpendLimit => Outcome::warn(15, &format!("{name} spending limit reached: raise it in the {name} console")),
            ProviderError::NotFound | ProviderError::Forbidden | ProviderError::BadRequest(_) => Outcome::warn(14, FAILED_TEXT),
        };
        o.http = match e {
            ProviderError::Server(s) | ProviderError::BadRequest(s) => *s,
            _ => 0,
        };
        o
    }

    /// Parses and checks the reply; the code (never the model) sets risk and the panel lines.
    fn reply_outcome(&self, raw: &str) -> Outcome {
        match plan::parse(raw) {
            Err(r) => {
                if r == Reject::UnknownField {
                    let (at, key) = plan::unknown_field_at(raw);
                    metrics::unknown_field(at, key);
                }
                bad_reply(r)
            }
            Ok(out) => {
                let (code, steps, actions, plan) = match &out {
                    BrainOutput::Plan(steps) => (1, steps.len().min(255) as u8, steps.iter().map(|s| action_code(&s.action)).collect(), steps.clone()),
                    BrainOutput::Question(_) => (2, 0, Vec::new(), Vec::new()),
                };
                Outcome { code, lines: plan::render(&out), hold: PLAN_SECS, steps, http: 0, reject: 0, actions, plan }
            }
        }
    }
}

fn bad_reply(r: Reject) -> Outcome {
    let mut o = Outcome::warn(9, BAD_REPLY_TEXT);
    o.reject = r.code();
    o
}

impl SlowRouter for Brain {
    /// Two or more words after normalising: a word needs a letter or digit ("..." is none), and "please"
    /// is politeness, not a word ("pause please" is still one word, a fast rule's job).
    fn wants(&self, text: &str) -> bool {
        let words = text.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric));
        words.filter(|w| !w.trim_matches(|c: char| !c.is_alphanumeric()).eq_ignore_ascii_case("please")).count() >= MIN_WORDS
    }

    fn think(&self, text: &str, stopped_at: Instant) -> Reply {
        self.think_plan(text, stopped_at).0
    }

    /// The same lines as `think`, plus the parsed steps.
    fn think_plan(&self, text: &str, stopped_at: Instant) -> (Reply, Vec<Step>) {
        let ms = |clock: &Arc<dyn Clock>| clock.now().saturating_duration_since(stopped_at).as_millis() as u64;
        if text.chars().count() > MAX_TRANSCRIPT_CHARS {
            metrics::brain(10, 0, ms(&self.clock), 0, 0, 0, &[]);
            return (Reply { lines: vec![Line::new(TOO_LONG_TEXT, Kind::Info)], hold_secs: ERROR_SECS }, Vec::new());
        }
        let slot = match self.admit() {
            Ok(slot) => slot,
            Err(refusal) => {
                let o = refusal.outcome();
                metrics::brain(o.code, 0, ms(&self.clock), 0, 0, 0, &[]);
                return (Reply { lines: o.lines, hold_secs: o.hold }, Vec::new());
            }
        };
        // A panic anywhere in the call is caught: the talk shows one fixed line, the slot is freed.
        let (o, pcode) = catch_unwind(AssertUnwindSafe(|| self.run(text)))
            .unwrap_or_else(|_| (Outcome::warn(14, FAILED_TEXT), 0));
        drop(slot);
        metrics::brain(o.code, pcode, ms(&self.clock), o.steps, o.http, o.reject, &o.actions);
        (Reply { lines: o.lines, hold_secs: o.hold }, o.plan)
    }
}
