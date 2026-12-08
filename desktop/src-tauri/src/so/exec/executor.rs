// SPDX-License-Identifier: FSL-1.1-MIT
//! Runs a plan task: risk gate, link state, Chrome to front once, request, retries, stop, deadline.
//! Risk is recomputed here with `op_risk`; the step's own risk field is never read. No logging here
//! except through `metrics.rs` (integers only).

use super::ops::{cal_frozen, MAX_GUESTS, command_for, now_utc, WallClock};
use super::paste::{FrontApp, PasteError, Paster};
use super::{
    metrics, result_text, ExecConfig, Res, StepResult, BUSY_TEXT, CAL_SLOW_TEXT, CAL_STOPPED_INVITED_TEXT, CAL_STOPPED_TEXT, CONNECTING_TEXT, DOC_MAYBE_LEFT_TEXT, RESULT_SECS,
    RUNS_NOW, STOPPED_TEXT, TOO_MANY_GUESTS_TEXT,
};
use crate::so::brain::draft::{clean_draft, Writer, DEFAULT_WORDS};
use crate::so::brain::plan::{action_code, op_risk, ops_of, step_line, Action, MediaArg, OpKind, Step, MAX_STEPS};
use crate::so::hotkey::watcher::Clock;
use crate::so::link::commands::LinkState;
use crate::so::link::protocol::{Command, ResultCode};
use crate::so::link::server::{CmdReply, LinkError};
use crate::so::panel::{Kind, Line, MAX_CHARS};
use crate::so::rules::apps::{resolve, shown_name, AppCatalog, Resolve};
use crate::so::rules::hands::{AppLauncher, MediaKeys};
use crate::so::rules::phrase::MediaKey;
use crate::so::rules::router::{NEXT_TEXT, NO_ACCESSIBILITY_TEXT, PLAY_PAUSE_TEXT, PREVIOUS_TEXT};
use crate::so::rules::PlanRunner;
use crate::so::safety::activity::{Activity, Ev};
use crate::so::safety::approval::{ApprovalId, Desk, Frozen, Grant, Parked};
use crate::so::safety::risk::{gate, op_code, Gate};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub trait Browser: Send + Sync {
    fn link_state(&self) -> LinkState;
    fn request(&self, cmd: &Command, wait: Duration, stop: &AtomicBool) -> Result<CmdReply, LinkError>;
}

pub enum FrontError {
    NotInstalled,
    Failed,
}

pub trait ChromeFront: Send + Sync {
    fn front(&self) -> Result<(), FrontError>;
}

pub struct Effects {
    pub browser: Arc<dyn Browser>,
    pub chrome: Arc<dyn ChromeFront>,
    pub media: Arc<dyn MediaKeys>,
    pub apps: Arc<dyn AppCatalog>,
    pub launcher: Arc<dyn AppLauncher>,
    pub wall: Arc<dyn WallClock>,
    pub clock: Arc<dyn Clock>,
    /// Only called in slices of at most `poll`.
    pub sleep: Arc<dyn Fn(Duration) + Send + Sync>,
    /// 7a: the Docs text writer, the clipboard paster, the front-app check, the activity log, the approval desk.
    pub writer: Arc<dyn Writer>,
    pub paster: Arc<dyn Paster>,
    pub front: Arc<dyn FrontApp>,
    pub log: Arc<dyn Activity>,
    pub desk: Arc<Desk>,
}

pub struct TaskReport {
    pub steps: Vec<StepResult>,
    pub not_run: usize,
    pub retries: u8,
    pub busy: bool,
    /// Set when the task parked at an approval (the approval's id).
    pub awaiting: Option<ApprovalId>,
}

/// Panel events while a task runs.
enum Ui<'a> {
    Working { i: usize, n: usize, action: &'a Action },
    Connecting,
}

/// State of the one running task. `Cell` = a value that can change through a shared reference (the paste
/// callback borrows the task while a request updates the counters).
struct Task<'a> {
    id: u32,
    stop: &'a AtomicBool,
    start: Instant,
    retries: Cell<u8>,
    fronted: Cell<bool>,
    /// A request that may already have changed the world (a Save, a new Doc) went out in this step.
    sent: Cell<bool>,
    ui: &'a dyn Fn(Ui<'_>),
}

/// What a step needs from before an approval: the draft text and the frozen calendar values.
#[derive(Default)]
struct Carry {
    draft: Option<String>,
    cal: Option<Frozen>,
}

/// What a drive collected.
#[derive(Default)]
struct Out {
    results: Vec<StepResult>,
    texts: Vec<String>,
    awaiting: Option<ApprovalId>,
}

pub struct Executor {
    fx: Effects,
    cfg: ExecConfig,
    /// `Some(stop flag)` while a task runs. A fresh flag per task, so a stop with no task never lingers.
    running: Mutex<Option<Arc<AtomicBool>>>,
    next_task: AtomicU32,
}

/// Clears the running mark when the task ends, also on a panic.
struct Running<'a>(&'a Executor);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        *self.0.running.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// Which extension answers fit which command (anything else is a bad result).
fn valid(cmd: &Command, r: ResultCode) -> bool {
    use ResultCode::*;
    match cmd {
        Command::YtPlay { .. } => matches!(r, Playing | Ad | Paused | NoVideo | NeedsLogin | Consent | NoAccess | Timeout | BadCmd | Busy | Unsafe | Cancelled | Error),
        Command::CalSave { .. } => matches!(r, Saved | NeedsLogin | NoAccess | Timeout | BadCmd | Busy | Unsafe | Cancelled | Error),
        Command::DocsCheck => matches!(r, EditorOpen | NotFront | NeedsLogin | NoAccess | Timeout | BadCmd | Busy | Unsafe | Cancelled | Error),
        Command::DocsOpen => matches!(r, EditorOpen | NeedsLogin | NoAccess | Timeout | BadCmd | Busy | Unsafe | Cancelled | Error),
    }
}

fn clip(s: String) -> String {
    if s.chars().count() <= MAX_CHARS {
        s
    } else {
        s.chars().take(MAX_CHARS).collect()
    }
}

/// How a web op may be repeated.
#[derive(Clone, Copy)]
struct Retry {
    /// Safe to send again after a timeout or a lost link (YouTube only: Save and docs_open may have happened).
    idempotent: bool,
    /// False: one attempt only (`docs_check`).
    allowed: bool,
}

impl Executor {
    pub fn new(fx: Effects, cfg: ExecConfig) -> Arc<Self> {
        Arc::new(Executor { fx, cfg, running: Mutex::new(None), next_task: AtomicU32::new(0) })
    }

    /// Blocking. While another task runs: busy = true, steps empty, not_run = steps.len().
    pub fn run(&self, steps: &[Step]) -> TaskReport {
        self.go(steps, &|_| {}).0
    }

    /// Stops what runs: the task's flag (the link command waits on it, so it is cancelled too) and any approval
    /// waiting on the desk. True if there was something to stop.
    pub fn stop(&self) -> bool {
        let running = match self.running.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            Some(flag) => {
                flag.store(true, Ordering::SeqCst);
                true
            }
            None => false,
        };
        // The executor's lock is released before the desk is called (lock order, plan (d)).
        let pending = self.fx.desk.clear();
        running || pending
    }

    /// Runs the rest of a parked task after an approval. `Err(grant)` = not run (another task is running, or the
    /// grant went stale); the caller puts it back with `Desk::restore`.
    pub fn try_resume(&self, g: Grant) -> Result<TaskReport, Grant> {
        self.resume(g, &|_| {}).map(|r| r.0)
    }

    pub fn busy(&self) -> bool {
        self.running.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    /// Takes the one running slot; `None` if a task runs.
    fn begin(&self) -> Option<(Arc<AtomicBool>, Running<'_>)> {
        let stop = Arc::new(AtomicBool::new(false));
        let mut g = self.running.lock().unwrap_or_else(|e| e.into_inner());
        if g.is_some() {
            return None;
        }
        *g = Some(stop.clone());
        drop(g);
        Some((stop, Running(self)))
    }

    /// The task: the report plus the panel text of each finished step.
    fn go(&self, steps: &[Step], ui: &dyn Fn(Ui<'_>)) -> (TaskReport, Vec<String>) {
        let Some((stop, _running)) = self.begin() else {
            metrics::exec(3, 0, 0, 0, 0);
            return (TaskReport { steps: Vec::new(), not_run: steps.len(), retries: 0, busy: true, awaiting: None }, Vec::new());
        };
        let id = self.next_task.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
        self.fx.log.record(Ev::TaskStart, id, steps.first().map_or(0, |s| action_code(&s.action)), 0, 0);
        let t = Task { id, stop: &stop, start: self.fx.clock.now(), retries: Cell::new(0), fronted: Cell::new(false), sent: Cell::new(false), ui };
        let mut out = Out::default();
        if steps.len() > MAX_STEPS {
            // Too long a plan: nothing runs.
            let first = steps.first().and_then(|s| ops_of(&s.action).first().copied()).unwrap_or(OpKind::OpenUrl);
            let sr = StepResult { op: first, res: Res::Refused };
            out.texts.push(result_text(&sr, false));
            out.results.push(sr);
            metrics::exec(2, op_code(first), Res::Refused.code(), 0, 0);
        } else {
            self.drive(&t, steps, 0, None, &mut out);
        }
        let texts = std::mem::take(&mut out.texts);
        (self.report(&t, steps, 0, out), texts)
    }

    /// The rest of a parked task. Same running slot and stop flag as `go`; the deadline starts fresh; the
    /// retries already used and the task number travel in `Parked`. The grant is checked against the desk's epoch
    /// after the slot is taken, so a stop that came earlier is seen here and a stop that comes later sees the flag.
    fn resume(&self, g: Grant, ui: &dyn Fn(Ui<'_>)) -> Result<(TaskReport, Vec<String>, usize), Grant> {
        let Some((stop, _running)) = self.begin() else { return Err(g) };
        if !self.fx.desk.current(&g) {
            return Err(g);
        }
        let Parked { steps, at, draft, cal, retries, task } = g.into_parked();
        let t = Task { id: task, stop: &stop, start: self.fx.clock.now(), retries: Cell::new(retries), fronted: Cell::new(false), sent: Cell::new(false), ui };
        let mut out = Out::default();
        self.drive(&t, &steps, at, Some(Carry { draft, cal }), &mut out);
        let texts = std::mem::take(&mut out.texts);
        Ok((self.report(&t, &steps, at, out), texts, at))
    }

    fn report(&self, t: &Task<'_>, steps: &[Step], from: usize, out: Out) -> TaskReport {
        TaskReport {
            not_run: steps.len().saturating_sub(from + out.results.len()),
            steps: out.results,
            retries: t.retries.get(),
            busy: false,
            awaiting: out.awaiting,
        }
    }

    /// Steps `from..` in order; stops at the first failure, a stop, or a park.
    fn drive(&self, t: &Task<'_>, steps: &[Step], from: usize, mut carry: Option<Carry>, out: &mut Out) {
        for (i, step) in steps.iter().enumerate().skip(from) {
            if t.stop.load(Ordering::SeqCst) {
                break;
            }
            let began = self.fx.clock.now();
            let (sr, text, awaiting) = if self.late(t) {
                let first = ops_of(&step.action).first().copied().unwrap_or(OpKind::OpenUrl);
                let sr = StepResult { op: first, res: Res::Deadline };
                let text = result_text(&sr, false);
                (sr, text, None)
            } else {
                (t.ui)(Ui::Working { i: i + 1, n: steps.len(), action: &step.action });
                self.step(t, steps, i, carry.take())
            };
            let ms = self.fx.clock.now().saturating_duration_since(began).as_millis() as u64;
            metrics::exec(if sr.res.ok() { 1 } else { 2 }, op_code(sr.op), sr.res.code(), ms, t.retries.get());
            if awaiting.is_none() {
                // A park is logged by the desk itself. A stop is logged here exactly once (the desk logs only
                // an approval it dropped).
                let ev = if sr.res == Res::Stopped { Ev::Stopped } else { Ev::Step };
                self.fx.log.record(ev, t.id, action_code(&step.action), op_code(sr.op), sr.res.code());
            }
            let go_on = awaiting.is_none() && (sr.res == Res::NotYet || sr.res.ok());
            out.awaiting = awaiting;
            out.results.push(sr);
            out.texts.push(text);
            if !go_on {
                break;
            }
        }
    }

    fn since(&self, t: Instant) -> Duration {
        self.fx.clock.now().saturating_duration_since(t)
    }

    fn late(&self, t: &Task<'_>) -> bool {
        self.since(t.start) >= self.cfg.task_deadline
    }

    /// Stop first, then the deadline.
    fn halted(&self, t: &Task<'_>) -> Option<Res> {
        if t.stop.load(Ordering::SeqCst) {
            Some(Res::Stopped)
        } else if self.late(t) {
            Some(Res::Deadline)
        } else {
            None
        }
    }

    /// Sleeps `total` in slices of at most `poll`; stop and deadline are checked between slices.
    fn nap(&self, t: &Task<'_>, total: Duration) -> Option<Res> {
        let slice = self.cfg.poll.max(Duration::from_millis(1));
        let mut left = total;
        while !left.is_zero() {
            if let Some(h) = self.halted(t) {
                return Some(h);
            }
            let s = left.min(slice);
            (self.fx.sleep)(s);
            left -= s;
        }
        self.halted(t)
    }

    /// One step: its ops in order. Each op passes `gate(op_risk(..))`: Run goes on, Refuse ends the step, and the
    /// first op that needs the user's OK parks the rest of the task (a resumed step is already approved: one
    /// approval covers the rest of that step only). `Step.risk` is never read.
    fn step(&self, t: &Task<'_>, steps: &[Step], i: usize, carry: Option<Carry>) -> (StepResult, String, Option<ApprovalId>) {
        let a = &steps[i].action;
        let ops = ops_of(a);
        let Some(&first) = ops.first() else {
            let sr = StepResult { op: OpKind::OpenUrl, res: Res::Failed };
            return (sr, result_text(&sr, false), None);
        };
        let approved = carry.is_some();
        let mut carry = carry.unwrap_or_default();
        // A resumed step continues at the op that needed the OK (the ops before it are Safe and done).
        let start = if approved { ops.iter().position(|op| gate(op_risk(*op, a)) != Gate::Run).unwrap_or(ops.len()) } else { 0 };
        let guests = matches!(a, Action::CalendarNewEvent { guests, .. } if !guests.is_empty());
        let mut last = StepResult { op: first, res: Res::Done };
        let mut extra: Option<String> = None;
        t.sent.set(false);
        for &op in ops.iter().skip(start) {
            if let Some(h) = self.halted(t) {
                last = StepResult { op, res: h };
                extra = None;
                break;
            }
            match gate(op_risk(op, a)) {
                Gate::Refuse => {
                    last = StepResult { op, res: Res::Refused };
                    extra = None;
                    break;
                }
                Gate::Park if !approved => return self.park(t, steps, i, op, carry),
                Gate::Park | Gate::Run => {}
            }
            let (res, text) = self.run_op(t, op, a, &mut carry);
            last = StepResult { op, res };
            extra = text;
            if !res.ok() {
                break;
            }
        }
        let text = extra.or_else(|| self.special_text(t, &last, guests)).unwrap_or_else(|| result_text(&last, guests));
        (last, text, None)
    }

    /// The texts that depend on whether a request that may have changed something was already sent.
    fn special_text(&self, t: &Task<'_>, sr: &StepResult, guests: bool) -> Option<String> {
        if !t.sent.get() {
            return None;
        }
        let text = match (sr.op, sr.res) {
            (OpKind::CalendarSave, Res::Stopped) => {
                if guests {
                    CAL_STOPPED_INVITED_TEXT
                } else {
                    CAL_STOPPED_TEXT
                }
            }
            (
                OpKind::CalendarSave,
                Res::LinkTimeout | Res::Lost | Res::Deadline | Res::BadResult | Res::Ext(ResultCode::Timeout | ResultCode::Error | ResultCode::Cancelled),
            ) => CAL_SLOW_TEXT,
            (OpKind::DocsOpen, Res::Stopped) => DOC_MAYBE_LEFT_TEXT,
            _ => return None,
        };
        Some(text.to_string())
    }

    /// Parks the task at `op`: the desk keeps the rest of the chain, the executor is free. A Doc's draft is
    /// already in `carry`; a Calendar step's values are frozen here, once, for the review and the resume.
    fn park(&self, t: &Task<'_>, steps: &[Step], i: usize, op: OpKind, mut carry: Carry) -> (StepResult, String, Option<ApprovalId>) {
        let a = &steps[i].action;
        let fail = |res: Res| {
            let sr = StepResult { op, res };
            (sr, result_text(&sr, false), None)
        };
        if op == OpKind::CalendarSave {
            match self.freeze(a) {
                Ok(f) => carry.cal = Some(f),
                Err(r) => {
                    let (sr, text, id) = fail(r);
                    let many = matches!(a, Action::CalendarNewEvent { guests, .. } if guests.len() > MAX_GUESTS);
                    return if many && r == Res::Failed { (sr, TOO_MANY_GUESTS_TEXT.to_string(), id) } else { (sr, text, id) };
                }
            }
        }
        if matches!(op, OpKind::DocsOpen | OpKind::DocsPaste) && carry.draft.is_none() {
            return fail(Res::Failed);
        }
        if t.stop.load(Ordering::SeqCst) {
            return fail(Res::Stopped);
        }
        let id = self.fx.desk.park(Parked { steps: steps.to_vec(), at: i, draft: carry.draft, cal: carry.cal, retries: t.retries.get(), task: t.id });
        if t.stop.load(Ordering::SeqCst) {
            // A stop slipped in while parking: nothing may stay pending after it.
            self.fx.desk.clear();
            return fail(Res::Stopped);
        }
        let sr = StepResult { op, res: Res::Awaiting };
        (sr, result_text(&sr, false), Some(id))
    }

    /// The Calendar values of a step, computed once (`Frozen`).
    fn freeze(&self, a: &Action) -> Result<Frozen, Res> {
        match a {
            Action::CalendarNewEvent { title, date, time, minutes, guests } => cal_frozen(title, date, time, *minutes, guests, &*self.fx.wall),
            _ => Err(Res::Failed),
        }
    }

    /// One op that passed the gate. Returns its result and, for some, the exact panel text.
    fn run_op(&self, t: &Task<'_>, op: OpKind, a: &Action, carry: &mut Carry) -> (Res, Option<String>) {
        if !RUNS_NOW.contains(&op) {
            return (Res::NotYet, Some(format!("Not available yet: {}", step_line(a))));
        }
        match op {
            OpKind::AppOpen | OpKind::AppSwitch | OpKind::MediaKey => self.local(op, a),
            OpKind::YoutubePlay | OpKind::DocsOpen => match command_for(op, a, &*self.fx.wall) {
                Ok(cmd) => {
                    let (base, idempotent) = if op == OpKind::YoutubePlay { (self.cfg.yt_wait, true) } else { (self.cfg.page_wait, false) };
                    (self.web(t, &cmd, base, Retry { idempotent, allowed: true }), None)
                }
                Err(r) => (r, None),
            },
            OpKind::DocsDraft => (self.draft(t, a, carry), None),
            OpKind::DocsPaste => self.paste(t, carry),
            OpKind::CalendarSave => (self.calendar(t, carry.cal.take(), a), None),
            _ => (Res::Failed, None),
        }
    }

    /// The AI draft, on a helper thread so a stop (or the deadline) is seen every `poll`; a result that arrives
    /// after a stop is dropped.
    fn draft(&self, t: &Task<'_>, a: &Action, carry: &mut Carry) -> Res {
        let Action::DocsNew { topic, words } = a else { return Res::Failed };
        let (tx, rx) = channel();
        let (writer, topic, words) = (self.fx.writer.clone(), topic.clone(), words.unwrap_or(DEFAULT_WORDS));
        let spawned = std::thread::Builder::new().name("so-draft".into()).spawn(move || {
            let _ = tx.send(writer.draft(&topic, words));
        });
        if spawned.is_err() {
            return Res::Failed;
        }
        let began = self.fx.clock.now();
        let poll = self.cfg.poll.max(Duration::from_millis(1));
        let got = loop {
            match rx.recv_timeout(poll) {
                Ok(r) => break r,
                Err(RecvTimeoutError::Timeout) => {
                    if let Some(h) = self.halted(t) {
                        return h;
                    }
                    if self.since(began) >= self.cfg.draft_wait {
                        return Res::Draft(crate::so::brain::draft::DraftError::Timeout);
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return Res::Draft(crate::so::brain::draft::DraftError::Failed),
            }
        };
        if let Some(h) = self.halted(t) {
            return h; // a late result is dropped
        }
        // The cleaned text is what the review shows and what is pasted (O3): hidden characters are gone before it parks.
        match got.and_then(|raw| clean_draft(&raw)) {
            Ok(text) => {
                carry.draft = Some(text);
                Res::Done
            }
            Err(e) => Res::Draft(e),
        }
    }

    /// Paste the approved draft: `docs_check` and the Chrome check run inside the paster's `ready()`, after the
    /// clipboard was written and before Cmd+V. The text pasted is only `carry.draft` (from `Parked`).
    fn paste(&self, t: &Task<'_>, carry: &Carry) -> (Res, Option<String>) {
        let Some(text) = carry.draft.as_deref() else { return (Res::Failed, None) };
        let ready = || -> Result<(), PasteError> {
            if t.stop.load(Ordering::SeqCst) {
                return Err(PasteError::Stopped);
            }
            match self.web(t, &Command::DocsCheck, self.cfg.docs_check_wait, Retry { idempotent: false, allowed: false }) {
                Res::Ext(ResultCode::EditorOpen) => {}
                Res::Stopped => return Err(PasteError::Stopped),
                _ => return Err(PasteError::NotFront),
            }
            if !self.fx.front.is_chrome() {
                return Err(PasteError::NotChrome);
            }
            Ok(())
        };
        match self.fx.paster.paste(text, &ready, t.stop) {
            // Pasted, then stopped: the text is in the Doc.
            Ok(()) if t.stop.load(Ordering::SeqCst) => (Res::Stopped, Some(STOPPED_TEXT.to_string())),
            Ok(()) => (Res::Done, None),
            Err(PasteError::Stopped) => (Res::Stopped, None),
            Err(e) => (Res::Paste(e), None),
        }
    }

    /// Save the event from its frozen values; the start must still be ahead (a long review).
    fn calendar(&self, t: &Task<'_>, frozen: Option<Frozen>, a: &Action) -> Res {
        let frozen = match frozen {
            Some(f) => f,
            None => match self.freeze(a) {
                Ok(f) => f,
                Err(r) => return r,
            },
        };
        match now_utc(&*self.fx.wall) {
            Some(now) if frozen.start > now => {}
            Some(_) => return Res::PastTime,
            None => return Res::Failed,
        }
        self.web(t, &Command::CalSave { url: frozen.url }, self.cfg.cal_wait, Retry { idempotent: false, allowed: true })
    }

    /// Media key and app open/switch: the step-3 effects. The app comes from the installed list, never
    /// from the spoken name.
    fn local(&self, op: OpKind, a: &Action) -> (Res, Option<String>) {
        match (op, a) {
            (OpKind::MediaKey, Action::Media { key }) => {
                let (k, text) = match key {
                    MediaArg::PlayPause => (MediaKey::PlayPause, PLAY_PAUSE_TEXT),
                    MediaArg::Next => (MediaKey::Next, NEXT_TEXT),
                    MediaArg::Previous => (MediaKey::Previous, PREVIOUS_TEXT),
                };
                match self.fx.media.press(k) {
                    Ok(()) => (Res::Done, Some(text.to_string())),
                    Err(_) => (Res::Failed, Some(NO_ACCESSIBILITY_TEXT.to_string())),
                }
            }
            (OpKind::AppOpen | OpKind::AppSwitch, Action::OpenApp { name } | Action::SwitchApp { name }) => {
                let shown = shown_name(name);
                match resolve(name, &self.fx.apps.list()) {
                    Resolve::Found(app) => {
                        let verb = if op == OpKind::AppSwitch { "Switching to" } else { "Opening" };
                        match self.fx.launcher.open(&app.path) {
                            Ok(()) => (Res::Done, Some(format!("{verb} {shown}"))),
                            Err(_) => (Res::Failed, Some(format!("Couldn't open {shown}"))),
                        }
                    }
                    Resolve::NotFound => (Res::AppNotFound, Some(format!("I couldn't find an app called {shown}"))),
                    Resolve::Ambiguous(names) => {
                        let names: Vec<String> = names.iter().map(|n| shown_name(n)).collect();
                        (Res::AppAmbiguous, Some(format!("More than one app matches {shown}: {}. Say the full name.", names.join(", "))))
                    }
                }
            }
            _ => (Res::Failed, None),
        }
    }

    /// Link state, then Chrome to the front once per task, then wait for the extension to connect.
    /// NotPaired, PortBusy and KeychainError come first: Chrome is not touched for them.
    fn prepare(&self, t: &Task<'_>) -> Result<(), Res> {
        let link_ok = |s: LinkState| match s {
            LinkState::NotPaired => Err(Res::NotPaired),
            LinkState::PortBusy => Err(Res::PortBusy),
            LinkState::KeychainError => Err(Res::KeychainError),
            LinkState::Connected | LinkState::NotFound => Ok(s),
        };
        let mut state = link_ok(self.fx.browser.link_state())?;
        if !t.fronted.get() {
            self.fx.chrome.front().map_err(|e| match e {
                FrontError::NotInstalled => Res::ChromeMissing,
                FrontError::Failed => Res::Failed,
            })?;
            t.fronted.set(true);
        }
        let began = self.fx.clock.now();
        let mut said = false;
        while state != LinkState::Connected {
            if let Some(h) = self.halted(t) {
                return Err(h);
            }
            let waited = self.since(began);
            if waited >= self.cfg.link_wait {
                return Err(Res::NotConnected);
            }
            if !said && waited >= self.cfg.connecting_after {
                (t.ui)(Ui::Connecting);
                said = true;
            }
            (self.fx.sleep)(self.cfg.poll.max(Duration::from_millis(1)).min(self.cfg.link_wait - waited));
            state = link_ok(self.fx.browser.link_state())?;
        }
        Ok(())
    }

    /// One web command with its retries. Retry only on not-sent (link NotConnected / Busy) and ext `busy`;
    /// idempotent ops (YouTube only) also on ext timeout / error and link Timeout / Lost. Save and `docs_open`
    /// may have happened once sent, and `docs_check` is one attempt.
    fn web(&self, t: &Task<'_>, cmd: &Command, base: Duration, retry: Retry) -> Res {
        loop {
            if let Some(h) = self.halted(t) {
                return h;
            }
            if let Err(r) = self.prepare(t) {
                return r;
            }
            let wait = base.min(self.cfg.task_deadline.saturating_sub(self.since(t.start)));
            if wait.is_zero() {
                return Res::Deadline;
            }
            let answer = self.fx.browser.request(cmd, wait, t.stop);
            if matches!(answer, Ok(_) | Err(LinkError::Timeout | LinkError::Lost | LinkError::Stopped)) {
                t.sent.set(true);
            }
            let (res, again) = match answer {
                Ok(rep) if !valid(cmd, rep.r) => (Res::BadResult, false),
                Ok(rep) => (Res::Ext(rep.r), rep.r == ResultCode::Busy || (retry.idempotent && matches!(rep.r, ResultCode::Timeout | ResultCode::Error))),
                Err(LinkError::NotConnected) => (Res::NotConnected, true),
                Err(LinkError::Busy) => (Res::Failed, true),
                Err(LinkError::Timeout) => (Res::LinkTimeout, retry.idempotent),
                Err(LinkError::Lost) => (Res::Lost, retry.idempotent),
                Err(LinkError::TooLong) => (Res::TooLong, false),
                Err(LinkError::Stopped) => return Res::Stopped,
            };
            if !again || !retry.allowed {
                // A deadline that passed wins over a timeout that is not retried (docs_open).
                if matches!(res, Res::LinkTimeout | Res::Ext(ResultCode::Timeout)) && self.late(t) {
                    return Res::Deadline;
                }
                return res;
            }
            if let Some(h) = self.halted(t) {
                return h;
            }
            if t.retries.get() >= self.cfg.max_retries {
                return res;
            }
            t.retries.set(t.retries.get() + 1);
            if let Some(h) = self.nap(t, self.cfg.retry_pause) {
                return h;
            }
        }
    }
}

/// The panel lines of a running task: "Working (step i of n): ..." and "Connecting to Chrome…".
fn panel_ui<'a>(show: &'a dyn Fn(Vec<Line>)) -> impl Fn(Ui<'_>) + 'a {
    let working = Mutex::new(String::new());
    move |u: Ui<'_>| {
        let mut lines = Vec::new();
        {
            let mut w = working.lock().unwrap_or_else(|e| e.into_inner());
            if let Ui::Working { i, n, action } = u {
                *w = clip(format!("Working (step {i} of {n}): {}", step_line(action)));
            }
            lines.push(Line::new(w.clone(), Kind::Info));
        }
        if matches!(u, Ui::Connecting) {
            lines.push(Line::new(CONNECTING_TEXT, Kind::Info));
        }
        show(lines);
    }
}

/// The last 4 results (a failure stays visible), numbered by step (`base` = steps before the first one here), then
/// what was not run (not while an approval waits: those steps run after it).
fn show_report(show: &dyn Fn(Vec<Line>), report: &TaskReport, texts: &[String], base: usize) {
    let first = report.steps.len().saturating_sub(4);
    let mut lines: Vec<Line> = report
        .steps
        .iter()
        .zip(texts)
        .enumerate()
        .skip(first)
        .map(|(i, (sr, text))| Line::new(clip(format!("{}. {text}", base + i + 1)), if sr.res.ok() || sr.res == Res::NotYet { Kind::Info } else { Kind::Warn }))
        .collect();
    if report.not_run > 0 && report.awaiting.is_none() {
        let n = report.not_run;
        lines.push(Line::new(format!("Not run: {n} more step{}", if n == 1 { "" } else { "s" }), Kind::Info));
    }
    if !lines.is_empty() {
        show(lines);
    }
}

impl PlanRunner for Executor {
    fn run_plan(&self, steps: &[Step], show: &dyn Fn(Vec<Line>)) -> u64 {
        let ui = panel_ui(show);
        let (report, texts) = self.go(steps, &ui);
        let _ = report.retries; // already logged per op; kept on the report for `run` callers
        if report.busy {
            show(vec![Line::new(BUSY_TEXT, Kind::Warn)]);
            return RESULT_SECS;
        }
        if steps.len() > MAX_STEPS {
            // A plan over the limit never runs: one plain line, no numbering (test X12).
            show(vec![Line::new(texts.first().cloned().unwrap_or_default(), Kind::Warn)]);
            return RESULT_SECS;
        }
        show_report(show, &report, &texts, 0);
        RESULT_SECS
    }

    fn resume_plan(&self, g: Grant, show: &dyn Fn(Vec<Line>)) -> Result<u64, Grant> {
        let ui = panel_ui(show);
        let (report, texts, base) = self.resume(g, &ui)?;
        show_report(show, &report, &texts, base);
        Ok(RESULT_SECS)
    }
}

// `run` and `busy` are the plain-call API (tests, step 7); the app goes through `run_plan`. Same
// reference trick as so/mod.rs: no dead-code warning, no allow.
const _: () = {
    let _ = Executor::run;
    let _ = Executor::busy;
    let _ = Executor::try_resume;
};
