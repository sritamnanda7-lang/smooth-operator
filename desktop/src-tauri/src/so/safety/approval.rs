// SPDX-License-Identifier: FSL-1.1-MIT
//! Approvals: a `Grant` is a one-use ticket only the `Desk` can make. The desk holds the one pending
//! approval, the epoch (a counter proving nothing changed meanwhile) and the swallow set.
//! Lock order (plan (d)): `busy()` before the desk lock; the executor never holds its lock while calling the
//! desk; the desk never calls the panel or the log while holding its lock (it collects them and runs them after).

use super::activity::{Activity, Ev};
use crate::so::brain::plan::{action_code, hidden, op_risk, ops_of, step_line, Action, Risk, Step};
use crate::so::exec::Res;
use crate::so::hotkey::watcher::Clock;
use crate::so::panel::ReviewView;
use crate::so::safety::risk::{gate, op_code, Gate, OpKind};
use crate::so::settings::HotkeyChoice;
use chrono::{DateTime, Utc};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::thread::Thread;
use std::time::{Duration, Instant};

pub type ApprovalId = u64;

/// A chord = the hotkey held with this key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChordKey {
    Enter,
    Esc,
}

/// Calendar values computed once at park time; the review and the resume use only this.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frozen {
    pub url: String,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub when: String,
}

/// The rest of a task, waiting for the user's OK.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parked {
    pub steps: Vec<Step>,
    pub at: usize,
    pub draft: Option<String>,
    pub cal: Option<Frozen>,
    pub retries: u8,
    pub task: u32,
}

/// No derives and no public constructor: built only in this file.
pub struct Grant {
    id: ApprovalId,
    epoch: u64,
    expires: Instant,
    /// Boxed so `Result<_, Grant>` stays small (clippy `result_large_err`); the public API is unchanged.
    parked: Box<Parked>,
}

impl Grant {
    pub fn id(&self) -> ApprovalId {
        self.id
    }
    pub fn parked(&self) -> &Parked {
        &self.parked
    }
    pub fn into_parked(self) -> Parked {
        *self.parked
    }
}

/// Why a press did nothing.
#[derive(Debug, PartialEq, Eq)]
pub enum Why {
    NonePending,
    NotVisible,
    Held,
    Expired,
    RiskChanged,
    Busy,
}

pub enum Decision {
    Granted(Grant),
    Skipped { not_run: usize, line: String },
    Ignored(Why),
}

pub struct ApprovalConfig {
    pub arm_delay: Duration,
    pub ttl: Duration,
}

pub const APPROVAL: ApprovalConfig = ApprovalConfig { arm_delay: Duration::from_millis(700), ttl: Duration::from_secs(600) };

/// The keys the watcher drops while an approval is pending: {target+Return, target+KeypadEnter, target+Escape}.
pub trait SwallowSet: Send + Sync {
    fn fill(&self);
    fn empty(&self);
}

/// What the desk tells the panel side on its own (the expiry thread has no caller to return to). Called after
/// the desk lock is released.
pub trait DeskUi: Send + Sync {
    /// The pending approval ran out: hide its review.
    fn expired(&self);
}

/// An activity row: (event, task, action code, op code, result code).
type Row = (Ev, u32, u8, u8, u8);

struct Pending {
    id: ApprovalId,
    parked: Parked,
    expires: Instant,
}

#[derive(Default)]
struct State {
    /// Bumped by `park` and `clear` (never by `restore`): a grant from an older epoch is dead.
    epoch: u64,
    next_id: ApprovalId,
    pending: Option<Pending>,
    /// The review of this approval is on screen, since `shown_at`.
    visible: Option<ApprovalId>,
    shown_at: Option<Instant>,
    /// The press (hotkey-down time) that last decided something: it never decides again.
    last_decided: Option<Instant>,
    /// The expiry thread, while there is something to expire.
    thread: Option<Thread>,
}

enum Wait {
    Sleep(Duration),
    Expired,
    Done,
}

/// The one pending approval. A "mutex" is a lock: one thread inside at a time.
pub struct Desk {
    cfg: ApprovalConfig,
    clock: Arc<dyn Clock>,
    swallow: Arc<dyn SwallowSet>,
    log: Arc<dyn Activity>,
    busy: Arc<dyn Fn() -> bool + Send + Sync>,
    /// "Is a review on screen?" (the panel's flag). Unset = yes, so a desk without a panel behaves as before.
    on_screen: OnceLock<Arc<dyn Fn() -> bool + Send + Sync>>,
    ui: OnceLock<Arc<dyn DeskUi>>,
    state: Mutex<State>,
    me: Weak<Desk>,
}

/// The longest the expiry thread sleeps in one go.
const MAX_NAP: Duration = Duration::from_secs(30);

/// The first op of the step at `p.at` that needs the user (everything before it is Safe and already done).
fn first_gated(p: &Parked) -> Option<(OpKind, &Action)> {
    let a = &p.steps.get(p.at)?.action;
    ops_of(a).iter().copied().find(|op| gate(op_risk(*op, a)) != Gate::Run).map(|op| (op, a))
}

fn row(ev: Ev, p: &Parked, res: Res) -> Row {
    let act = p.steps.get(p.at).map_or(0, |s| action_code(&s.action));
    let op = first_gated(p).map_or(0, |(op, _)| op_code(op));
    (ev, p.task, act, op, res.code())
}

impl Desk {
    /// Lock order per the plan (d).
    pub fn new(
        cfg: ApprovalConfig,
        clock: Arc<dyn Clock>,
        swallow: Arc<dyn SwallowSet>,
        log: Arc<dyn Activity>,
        busy: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Arc<Self> {
        Arc::new_cyclic(|me| Desk { cfg, clock, swallow, log, busy, on_screen: OnceLock::new(), ui: OnceLock::new(), state: Mutex::new(State::default()), me: me.clone() })
    }

    /// Where the expiry thread says "hide the review". Set once.
    pub fn set_ui(&self, ui: Arc<dyn DeskUi>) {
        let _ = self.ui.set(ui);
    }

    /// Where the desk asks whether a review is really on screen (read before the lock, like `busy`). Set once.
    pub fn set_on_screen(&self, f: Arc<dyn Fn() -> bool + Send + Sync>) {
        let _ = self.on_screen.set(f);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn write(&self, rows: Vec<Row>) {
        for (ev, task, act, op, res) in rows {
            self.log.record(ev, task, act, op, res);
        }
    }

    /// Wakes the expiry thread so it looks again (it ends when nothing is pending).
    fn nudge(st: &State) {
        if let Some(t) = &st.thread {
            t.unpark();
        }
    }

    /// Starts the expiry thread unless one runs. It lives only while an approval is pending.
    fn ensure_thread(&self, st: &mut State) {
        if st.thread.is_some() {
            return;
        }
        let me = self.me.clone();
        let spawned = std::thread::Builder::new().name("so-approval".into()).spawn(move || loop {
            let Some(desk) = me.upgrade() else { return };
            match desk.next_wait() {
                Wait::Sleep(d) => {
                    drop(desk);
                    std::thread::park_timeout(d);
                }
                Wait::Expired => {
                    if let Some(ui) = desk.ui.get() {
                        ui.expired();
                    }
                    // The pending approval is gone; loop to end the thread (or follow a newer one).
                }
                Wait::Done => return,
            }
        });
        // A failed spawn leaves expiry lazy: the next press sees it. The keys stay swallowed until then.
        if let Ok(h) = spawned {
            st.thread = Some(h.thread().clone());
        }
    }

    /// One look for the expiry thread: expire what is due, else how long to sleep; `Done` when nothing is pending
    /// (it clears its own mark in the same lock hold, so a later `park` starts a fresh thread).
    fn next_wait(&self) -> Wait {
        let now = self.clock.now();
        let mut rows = Vec::new();
        let wait = {
            let mut st = self.lock();
            match st.pending.as_ref().map(|p| p.expires) {
                None => {
                    st.thread = None;
                    Wait::Done
                }
                Some(exp) if now >= exp => {
                    self.expire_locked(&mut st, &mut rows);
                    Wait::Expired
                }
                Some(exp) => Wait::Sleep((exp - now).min(MAX_NAP)),
            }
        };
        self.write(rows);
        wait
    }

    /// Drops the pending approval as expired (empties the set, logs).
    fn expire_locked(&self, st: &mut State, rows: &mut Vec<Row>) {
        if let Some(p) = st.pending.take() {
            rows.push(row(Ev::Expired, &p.parked, Res::Awaiting));
        }
        st.visible = None;
        self.swallow.empty();
    }

    /// Epoch+1; replaces an older approval (`Ev::Replaced`); fills the swallow set; starts the expiry thread.
    pub fn park(&self, p: Parked) -> ApprovalId {
        let mut rows = Vec::new();
        let id = {
            let mut st = self.lock();
            st.epoch += 1;
            st.next_id += 1;
            let id = st.next_id;
            if let Some(old) = st.pending.take() {
                rows.push(row(Ev::Replaced, &old.parked, Res::Awaiting));
            }
            rows.push(row(Ev::Parked, &p, Res::Awaiting));
            let expires = self.clock.now() + self.cfg.ttl;
            st.pending = Some(Pending { id, parked: p, expires });
            st.visible = None;
            st.shown_at = None;
            self.swallow.fill();
            self.ensure_thread(&mut st);
            Self::nudge(&st);
            id
        };
        self.write(rows);
        id
    }

    /// Visibility only: the review of `id` is on screen now (the 700 ms re-arm starts).
    pub fn shown(&self, id: ApprovalId) {
        let now = self.clock.now();
        let mut st = self.lock();
        if st.pending.as_ref().is_some_and(|p| p.id == id) {
            st.visible = Some(id);
            st.shown_at = Some(now);
        }
    }

    pub fn hidden(&self) {
        self.lock().visible = None;
    }

    /// `hotkey+Enter` approves, `hotkey+Esc` skips; everything else is `Ignored`. The press must be visible, began
    /// at least `arm_delay` after the review was shown, the executor must be free, and Enter re-checks the risk.
    pub fn chord(&self, k: ChordKey, press_began: Instant) -> Decision {
        let busy = (self.busy)(); // before the desk lock (plan (d))
        let on_screen = self.on_screen.get().is_none_or(|f| f()); // also before the lock
        let now = self.clock.now();
        let mut rows = Vec::new();
        let (dec, expired) = {
            let mut st = self.lock();
            self.decide(&mut st, k, press_began, now, busy, on_screen, &mut rows)
        };
        self.write(rows);
        if expired {
            if let Some(ui) = self.ui.get() {
                ui.expired();
            }
        }
        dec
    }

    #[allow(clippy::too_many_arguments)]
    fn decide(&self, st: &mut State, k: ChordKey, began: Instant, now: Instant, busy: bool, on_screen: bool, rows: &mut Vec<Row>) -> (Decision, bool) {
        let ignored = |w: Why| (Decision::Ignored(w), false);
        let Some(p) = st.pending.as_ref() else { return ignored(Why::NonePending) };
        if now >= p.expires {
            self.expire_locked(st, rows);
            return (Decision::Ignored(Why::Expired), true);
        }
        let id = p.id;
        if st.visible != Some(id) || !on_screen {
            return ignored(Why::NotVisible);
        }
        let armed = st.shown_at.is_some_and(|s| began >= s + self.cfg.arm_delay);
        if !armed || st.last_decided == Some(began) {
            return ignored(Why::Held);
        }
        if busy {
            return ignored(Why::Busy);
        }
        let Some(pending) = st.pending.take() else { return ignored(Why::NonePending) };
        st.visible = None;
        Self::nudge(st); // the expiry thread ends now: nothing is pending
        st.last_decided = Some(began);
        self.swallow.empty();
        let parked = pending.parked;
        match k {
            ChordKey::Esc => {
                rows.push(row(Ev::Skipped, &parked, Res::Skipped));
                let not_run = parked.steps.len().saturating_sub(parked.at + 1);
                let line = match parked.steps.get(parked.at) {
                    Some(s) => {
                        let text = step_line(&s.action);
                        format!("Skipped: {}", text.strip_suffix(" (needs your OK)").unwrap_or(&text))
                    }
                    None => "Skipped".to_string(),
                };
                (Decision::Skipped { not_run, line }, false)
            }
            ChordKey::Enter => {
                let still_approve = first_gated(&parked).is_some_and(|(op, a)| op_risk(op, a) == Risk::Approve);
                if !still_approve {
                    rows.push(row(Ev::Denied, &parked, Res::Refused));
                    return (Decision::Ignored(Why::RiskChanged), false);
                }
                rows.push(row(Ev::Approved, &parked, Res::Awaiting));
                (Decision::Granted(Grant { id, epoch: st.epoch, expires: pending.expires, parked: Box::new(parked) }), false)
            }
        }
    }

    /// True while nothing has moved the epoch since this grant was made (the executor asks before it runs).
    pub fn current(&self, g: &Grant) -> bool {
        self.lock().epoch == g.epoch
    }

    /// Puts a grant back (same epoch only); false and logged if the epoch moved or it ran out.
    pub fn restore(&self, g: Grant) -> bool {
        let now = self.clock.now();
        let mut rows = Vec::new();
        let ok = {
            let mut st = self.lock();
            let Grant { id, epoch, expires, parked } = g;
            let parked = *parked;
            if st.epoch != epoch {
                // A newer approval took the desk (Replaced) or a stop cleared it (Stopped).
                let ev = if st.pending.is_some() { Ev::Replaced } else { Ev::Stopped };
                let res = if ev == Ev::Stopped { Res::Stopped } else { Res::Awaiting };
                rows.push(row(ev, &parked, res));
                false
            } else if now >= expires {
                rows.push(row(Ev::Expired, &parked, Res::Awaiting));
                false
            } else {
                st.pending = Some(Pending { id, parked, expires });
                st.visible = None;
                st.shown_at = None;
                self.swallow.fill();
                self.ensure_thread(&mut st);
                Self::nudge(&st);
                true
            }
        };
        self.write(rows);
        ok
    }

    /// Timer thread (and tests): expires the pending approval when due, empties the set, tells the panel side.
    pub fn expire_due(&self) -> bool {
        let now = self.clock.now();
        let mut rows = Vec::new();
        let due = {
            let mut st = self.lock();
            let due = st.pending.as_ref().is_some_and(|p| now >= p.expires);
            if due {
                self.expire_locked(&mut st, &mut rows);
            }
            due
        };
        self.write(rows);
        if due {
            if let Some(ui) = self.ui.get() {
                ui.expired();
            }
        }
        due
    }

    /// Stop: epoch+1, swallow set emptied. True if an approval was pending.
    pub fn clear(&self) -> bool {
        let mut rows = Vec::new();
        let had = {
            let mut st = self.lock();
            st.epoch += 1;
            let had = st.pending.take();
            st.visible = None;
            self.swallow.empty();
            Self::nudge(&st);
            if let Some(p) = &had {
                rows.push(row(Ev::Stopped, &p.parked, Res::Stopped));
            }
            had.is_some()
        };
        self.write(rows);
        had
    }

    pub fn parked(&self) -> Option<(ApprovalId, Parked)> {
        self.lock().pending.as_ref().map(|p| (p.id, p.parked.clone()))
    }

    /// An approval is pending and its review is on screen.
    pub fn review_up(&self) -> bool {
        let st = self.lock();
        st.pending.as_ref().is_some_and(|p| st.visible == Some(p.id))
    }
}

const REVIEW_MAX_CHARS: usize = crate::so::brain::draft::MAX_DRAFT_CHARS;

fn key_name(h: HotkeyChoice) -> &'static str {
    match h {
        HotkeyChoice::Fn => "Fn",
        HotkeyChoice::RightCmd => "Right Cmd",
        HotkeyChoice::RightCtrl => "Right Ctrl",
    }
}

/// Control and invisible characters become spaces (a newline stays in a Doc draft).
fn plain(s: &str, keep_newline: bool) -> String {
    s.chars().map(|c| if hidden(c) && !(keep_newline && c == '\n') { ' ' } else { c }).collect()
}

/// The review text, built from `Parked` only (never from anything else the app knows). Text only: the panel
/// shows it with `textContent`.
pub fn review_view(p: &Parked, hotkey: HotkeyChoice) -> ReviewView {
    let key = key_name(hotkey);
    let keys = |what: &str| format!("Hold {key} and press Enter to {what} · {key}+Esc to skip");
    let (title, body, keys) = match p.steps.get(p.at).map(|s| &s.action) {
        Some(Action::DocsNew { topic, .. }) => {
            let text = p.draft.as_deref().unwrap_or("");
            (format!("New Google Doc: {}", plain(topic, false)), plain(text, true), keys("paste this into a new Doc"))
        }
        Some(Action::CalendarNewEvent { title, guests, minutes, .. }) => {
            let when = p.cal.as_ref().map_or_else(|| format!("{} min", minutes.unwrap_or(60)), |c| c.when.clone());
            let mut body = format!("{}\n{}", plain(title, false), plain(&when, false));
            if !guests.is_empty() {
                let list: Vec<String> = guests.iter().map(|g| plain(g, false)).collect();
                body.push_str(&format!("\nGuests: {}", list.join(", ")));
            }
            ("New calendar event".to_string(), body, keys("save it and send the invitations"))
        }
        Some(a) => (plain(&step_line(a), false), String::new(), keys("go ahead")),
        None => ("Nothing to review".to_string(), String::new(), String::new()),
    };
    ReviewView { title, body: body.chars().take(REVIEW_MAX_CHARS).collect(), keys }
}

// `hidden` and `expire_due` are called by the panel side and tests, `id` and `parked` by tests (the app wires the
// panel in 7a increment 6). These references keep them compiled without a dead-code warning or an allow.
const _: () = {
    let _ = Desk::new;
    let _ = Desk::hidden;
    let _ = Desk::expire_due;
    let _ = Grant::id;
    let _ = Grant::parked;
};
