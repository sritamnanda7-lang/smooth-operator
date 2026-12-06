// SPDX-License-Identifier: FSL-1.1-MIT
//! Shared fakes for the step-6 tests (`exec_*`). Fakes only: a scripted browser (the extension link), a
//! scripted Chrome-to-front, the step-3 media/catalog/launcher fakes, a scripted zone/wall clock, a test
//! clock and a recording sleep that advances that clock (no real sleeping). Numbers follow
//! draft/step-6-plan.md (Rev 2).
use super::rules_support::{app, FakeCatalog, FakeClock, FakeLauncher, FakeMedia, Log};
use crate::so::brain::draft::{DraftError, Writer};
use crate::so::brain::plan::{Action, MediaArg, Risk, Step};
use crate::so::exec::executor::{Browser, ChromeFront, Effects, Executor, FrontError, TaskReport};
use crate::so::exec::ops::WallClock;
use crate::so::exec::paste::{FrontApp, PasteError, Paster};
use crate::so::exec::ExecConfig;
use crate::so::hotkey::watcher::Clock;
use crate::so::safety::activity::{Activity, Ev};
use crate::so::safety::approval::{ApprovalConfig, ChordKey, Decision, Desk, Grant, SwallowSet};
use crate::so::safety::{Controls, ControlsUi, DeskControls};
use crate::so::settings::HotkeyChoice;
use crate::so::link::commands::LinkState;
use crate::so::link::protocol::{Command, ResultCode};
use crate::so::link::server::{CmdReply, LinkError};
use crate::so::panel::{Kind, Line, ReviewView};
use crate::so::rules::PlanRunner;
use chrono::{DateTime, Duration as CDuration, LocalResult, NaiveDate, NaiveDateTime, Utc};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

// ---------- the config the tests use (distinct from EXEC so a hard-coded constant fails) ----------
pub const LINK_WAIT: Duration = Duration::from_secs(35);
pub const CONNECTING_AFTER: Duration = Duration::from_secs(1);
pub const POLL: Duration = Duration::from_millis(200);
pub const RETRY_PAUSE: Duration = Duration::from_secs(1);
pub const YT_WAIT: Duration = Duration::from_secs(41);
pub const PAGE_WAIT: Duration = Duration::from_secs(21);
pub const DEADLINE: Duration = Duration::from_secs(90);
/// 7a waits (distinct from `EXEC` so a hard-coded constant fails).
pub const DRAFT_WAIT: Duration = Duration::from_secs(41);
pub const DOCS_CHECK_WAIT: Duration = Duration::from_secs(6);
pub const CAL_WAIT: Duration = Duration::from_secs(33);
/// The draft the fake writer returns unless a test scripts another one.
pub const DRAFT: &str = "DRAFT-SENTINEL first paragraph.\nSecond paragraph of the essay.";

pub fn cfg() -> ExecConfig {
    ExecConfig {
        link_wait: LINK_WAIT,
        connecting_after: CONNECTING_AFTER,
        poll: POLL,
        retry_pause: RETRY_PAUSE,
        max_retries: 3,
        yt_wait: YT_WAIT,
        page_wait: PAGE_WAIT,
        task_deadline: DEADLINE,
        draft_wait: DRAFT_WAIT,
        docs_check_wait: DOCS_CHECK_WAIT,
        cal_wait: CAL_WAIT,
    }
}

/// 7a approval settings (the plan's `APPROVAL`: 700 ms re-arm, 600 s expiry).
pub fn approval_cfg() -> ApprovalConfig {
    ApprovalConfig { arm_delay: Duration::from_millis(700), ttl: Duration::from_secs(600) }
}

// ---------- steps ----------
pub fn yt(query: &str) -> Step {
    Step { action: Action::YoutubePlay { query: query.into() }, risk: Risk::Safe }
}
pub fn docs(topic: &str) -> Step {
    Step { action: Action::DocsNew { topic: topic.into(), words: Some(300) }, risk: Risk::Approve }
}
pub fn cal(title: &str, guests: &[&str]) -> Step {
    let guests: Vec<String> = guests.iter().map(|g| g.to_string()).collect();
    let risk = if guests.is_empty() { Risk::Safe } else { Risk::Approve };
    Step { action: Action::CalendarNewEvent { title: title.into(), date: "tomorrow".into(), time: "15:00".into(), minutes: None, guests }, risk }
}
pub fn media(key: MediaArg) -> Step {
    Step { action: Action::Media { key }, risk: Risk::Safe }
}
pub fn open_app(name: &str) -> Step {
    Step { action: Action::OpenApp { name: name.into() }, risk: Risk::Safe }
}
pub fn switch_app(name: &str) -> Step {
    Step { action: Action::SwitchApp { name: name.into() }, risk: Risk::Safe }
}
pub fn open_url(url: &str) -> Step {
    Step { action: Action::OpenUrl { url: url.into() }, risk: Risk::Safe }
}
pub fn web_search(q: &str) -> Step {
    Step { action: Action::WebSearch { query: q.into() }, risk: Risk::Safe }
}

// ---------- the scripted zone / wall clock ----------
/// A fixed UTC offset plus scripted DST trouble: `gaps` are local times that do not exist, `overlaps` are
/// local times that happen twice (`early` and `late` offsets in seconds east of UTC).
pub struct FakeWall {
    pub now: Mutex<NaiveDateTime>,
    pub offset_secs: i32,
    pub gaps: Vec<NaiveDateTime>,
    pub overlaps: Vec<(NaiveDateTime, i32, i32)>,
    /// From this local time on the offset is the second value (a one-way DST switch).
    pub switch: Option<(NaiveDateTime, i32)>,
    /// Added to the UTC offset of every local time (seconds east): a test sets it to model "the system time zone
    /// changed" between a park and a resume.
    pub tz_shift: std::sync::atomic::AtomicI32,
}
pub fn dt(y: i32, m: u32, d: u32, h: u32, min: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, min, 0).unwrap()
}
impl FakeWall {
    /// Now = 2026-11-15 10:00 (a Sunday) local, zone UTC+05:30.
    pub fn india() -> Arc<Self> {
        Self::at(dt(2026, 11, 15, 10, 0), 19_800)
    }
    pub fn at(now: NaiveDateTime, offset_secs: i32) -> Arc<Self> {
        Arc::new(FakeWall { now: Mutex::new(now), offset_secs, gaps: vec![], overlaps: vec![], switch: None, tz_shift: Default::default() })
    }
    pub fn with_dst(now: NaiveDateTime, offset_secs: i32, gaps: Vec<NaiveDateTime>, overlaps: Vec<(NaiveDateTime, i32, i32)>) -> Arc<Self> {
        Arc::new(FakeWall { now: Mutex::new(now), offset_secs, gaps, overlaps, switch: None, tz_shift: Default::default() })
    }
    /// Offset `before` until local time `at`, then `after` (no gap or overlap modelled).
    pub fn with_switch(now: NaiveDateTime, before: i32, at: NaiveDateTime, after: i32) -> Arc<Self> {
        Arc::new(FakeWall { now: Mutex::new(now), offset_secs: before, gaps: vec![], overlaps: vec![], switch: Some((at, after)), tz_shift: Default::default() })
    }
    fn utc(local: NaiveDateTime, offset: i32) -> DateTime<Utc> {
        DateTime::from_naive_utc_and_offset(local - CDuration::seconds(offset as i64), Utc)
    }
}
impl WallClock for FakeWall {
    fn now_local(&self) -> NaiveDateTime {
        *self.now.lock().unwrap()
    }
    fn to_utc(&self, local: NaiveDateTime) -> LocalResult<DateTime<Utc>> {
        if self.gaps.contains(&local) {
            return LocalResult::None;
        }
        if let Some((_, early, late)) = self.overlaps.iter().find(|o| o.0 == local) {
            return LocalResult::Ambiguous(Self::utc(local, *early), Self::utc(local, *late));
        }
        let offset = self.switch.filter(|s| local >= s.0).map_or(self.offset_secs, |s| s.1) + self.tz_shift.load(Ordering::SeqCst);
        LocalResult::Single(Self::utc(local, offset))
    }
}

// ---------- the scripted browser (the link to the extension) ----------
pub type Answer = Result<CmdReply, LinkError>;
pub fn ok(r: ResultCode) -> Answer {
    Ok(CmdReply { r, ms: 1234 })
}
pub fn err(e: LinkError) -> Answer {
    Err(e)
}

type StateFn = Box<dyn Fn() -> LinkState + Send + Sync>;
pub type SleepHook = Arc<Mutex<Option<Box<dyn Fn(usize) + Send + Sync>>>>;
type ReqHook = Box<dyn Fn(usize, &AtomicBool) + Send + Sync>;

pub struct FakeBrowser {
    pub log: Arc<Log>,
    state: Mutex<StateFn>,
    script: Mutex<VecDeque<Answer>>,
    pub reqs: Mutex<Vec<(Command, Duration)>>,
    /// Called at the start of every request with its index and the stop flag the executor passed.
    pub hook: Mutex<Option<ReqHook>>,
    hold: Mutex<bool>,
    hold_cv: Condvar,
    pub state_calls: AtomicUsize,
    /// True: do not turn a set stop flag into `Stopped` (a request that finished just before the stop).
    pub ignore_stop: AtomicBool,
}
impl FakeBrowser {
    pub fn new(log: Arc<Log>) -> Arc<Self> {
        Arc::new(FakeBrowser {
            log,
            state: Mutex::new(Box::new(|| LinkState::Connected)),
            script: Mutex::new(VecDeque::new()),
            reqs: Mutex::new(vec![]),
            hook: Mutex::new(None),
            hold: Mutex::new(false),
            hold_cv: Condvar::new(),
            state_calls: AtomicUsize::new(0),
            ignore_stop: AtomicBool::new(false),
        })
    }
    pub fn set_state(&self, f: impl Fn() -> LinkState + Send + Sync + 'static) {
        *self.state.lock().unwrap() = Box::new(f);
    }
    pub fn fixed(&self, s: LinkState) {
        self.set_state(move || s);
    }
    pub fn script(&self, answers: Vec<Answer>) {
        *self.script.lock().unwrap() = answers.into();
    }
    pub fn set_hook(&self, f: impl Fn(usize, &AtomicBool) + Send + Sync + 'static) {
        *self.hook.lock().unwrap() = Some(Box::new(f));
    }
    /// From now on `request` blocks (after logging) until `release`.
    pub fn hold(&self) {
        *self.hold.lock().unwrap() = true;
    }
    pub fn release(&self) {
        *self.hold.lock().unwrap() = false;
        self.hold_cv.notify_all();
    }
    pub fn reqs(&self) -> Vec<(Command, Duration)> {
        self.reqs.lock().unwrap().clone()
    }
    pub fn cmds(&self) -> Vec<Command> {
        self.reqs().into_iter().map(|r| r.0).collect()
    }
}
impl Browser for FakeBrowser {
    fn link_state(&self) -> LinkState {
        self.state_calls.fetch_add(1, Ordering::SeqCst);
        self.log.add("state");
        (self.state.lock().unwrap())()
    }
    fn request(&self, cmd: &Command, wait: Duration, stop: &AtomicBool) -> Answer {
        self.log.add("request");
        let index = {
            let mut r = self.reqs.lock().unwrap();
            r.push((cmd.clone(), wait));
            r.len() - 1
        };
        if let Some(h) = self.hook.lock().unwrap().as_ref() {
            h(index, stop);
        }
        let mut g = self.hold.lock().unwrap();
        let start = std::time::Instant::now();
        while *g && start.elapsed() < Duration::from_secs(5) {
            g = self.hold_cv.wait_timeout(g, Duration::from_millis(50)).unwrap().0;
        }
        drop(g);
        // The real `Link::request` returns Stopped as soon as the flag is set.
        if !self.ignore_stop.load(Ordering::SeqCst) && stop.load(Ordering::SeqCst) {
            return Err(LinkError::Stopped);
        }
        self.script.lock().unwrap().pop_front().unwrap_or(Err(LinkError::Lost))
    }
}

pub struct FakeChrome {
    pub log: Arc<Log>,
    pub result: Mutex<Result<(), FrontKind>>,
    pub fronts: AtomicUsize,
}
#[derive(Clone, Copy)]
pub enum FrontKind {
    NotInstalled,
    Failed,
}
impl FakeChrome {
    pub fn new(log: Arc<Log>) -> Arc<Self> {
        Arc::new(FakeChrome { log, result: Mutex::new(Ok(())), fronts: AtomicUsize::new(0) })
    }
    pub fn fails(&self, k: FrontKind) {
        *self.result.lock().unwrap() = Err(k);
    }
    pub fn fronts(&self) -> usize {
        self.fronts.load(Ordering::SeqCst)
    }
}
impl ChromeFront for FakeChrome {
    fn front(&self) -> Result<(), FrontError> {
        self.fronts.fetch_add(1, Ordering::SeqCst);
        self.log.add("front");
        match *self.result.lock().unwrap() {
            Ok(()) => Ok(()),
            Err(FrontKind::NotInstalled) => Err(FrontError::NotInstalled),
            Err(FrontKind::Failed) => Err(FrontError::Failed),
        }
    }
}

// ---------- 7a fakes: writer, paster, front app, activity log, swallow set ----------
type DraftAnswer = Result<String, DraftError>;
pub struct FakeWriter {
    pub calls: Mutex<Vec<(String, u16)>>,
    script: Mutex<VecDeque<DraftAnswer>>,
    /// Runs inside every `draft` call (tests stop the task from here).
    pub hook: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
}
impl FakeWriter {
    pub fn new() -> Arc<Self> {
        Arc::new(FakeWriter { calls: Mutex::new(vec![]), script: Mutex::new(VecDeque::new()), hook: Mutex::new(None) })
    }
    pub fn script(&self, answers: Vec<DraftAnswer>) {
        *self.script.lock().unwrap() = answers.into();
    }
    pub fn set_hook(&self, f: impl Fn() + Send + Sync + 'static) {
        *self.hook.lock().unwrap() = Some(Box::new(f));
    }
    pub fn calls(&self) -> Vec<(String, u16)> {
        self.calls.lock().unwrap().clone()
    }
}
impl Writer for FakeWriter {
    fn draft(&self, topic: &str, words: u16) -> Result<String, DraftError> {
        self.calls.lock().unwrap().push((topic.to_string(), words));
        if let Some(h) = self.hook.lock().unwrap().as_ref() {
            h();
        }
        self.script.lock().unwrap().pop_front().unwrap_or_else(|| Ok(DRAFT.to_string()))
    }
}

/// Follows the plan's paste contract with no OS: snapshot, write, `ready()`, stop re-check, Cmd+V, settle, restore.
/// `events` is the order things happened in; `pasted` the texts that reached Cmd+V.
pub struct FakePaster {
    pub pasted: Mutex<Vec<String>>,
    pub events: Mutex<Vec<&'static str>>,
    /// Runs while "settling" (after Cmd+V, before the restore).
    pub settle_hook: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    /// True: the board changes during `ready()` (plan P7): no Cmd+V, no restore, `Clipboard`.
    pub board_moves: AtomicBool,
}
impl FakePaster {
    pub fn new() -> Arc<Self> {
        Arc::new(FakePaster { pasted: Mutex::new(vec![]), events: Mutex::new(vec![]), settle_hook: Mutex::new(None), board_moves: AtomicBool::new(false) })
    }
    pub fn set_settle_hook(&self, f: impl Fn() + Send + Sync + 'static) {
        *self.settle_hook.lock().unwrap() = Some(Box::new(f));
    }
    pub fn pasted(&self) -> Vec<String> {
        self.pasted.lock().unwrap().clone()
    }
    pub fn events(&self) -> Vec<&'static str> {
        self.events.lock().unwrap().clone()
    }
    pub fn count(&self, what: &str) -> usize {
        self.events().iter().filter(|e| **e == what).count()
    }
    fn ev(&self, e: &'static str) {
        self.events.lock().unwrap().push(e);
    }
}
impl Paster for FakePaster {
    fn paste(&self, text: &str, ready: &dyn Fn() -> Result<(), PasteError>, stop: &AtomicBool) -> Result<(), PasteError> {
        self.ev("snapshot");
        self.ev("write");
        if let Err(e) = ready() {
            self.ev("restore");
            return Err(e);
        }
        if stop.load(Ordering::SeqCst) {
            self.ev("restore");
            return Err(PasteError::Stopped);
        }
        if self.board_moves.load(Ordering::SeqCst) {
            return Err(PasteError::Clipboard);
        }
        self.ev("cmd_v");
        self.pasted.lock().unwrap().push(text.to_string());
        if let Some(h) = self.settle_hook.lock().unwrap().as_ref() {
            h();
        }
        self.ev("restore");
        Ok(())
    }
}

pub struct FakeFront(pub AtomicBool);
impl FakeFront {
    pub fn new() -> Arc<Self> {
        Arc::new(FakeFront(AtomicBool::new(true)))
    }
    pub fn set_chrome(&self, yes: bool) {
        self.0.store(yes, Ordering::SeqCst);
    }
}
impl FrontApp for FakeFront {
    fn is_chrome(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// Records every activity row as the integers it was given.
pub type Row = (Ev, u32, u8, u8, u8);
#[derive(Default)]
pub struct FakeActivity {
    pub rows: Mutex<Vec<Row>>,
}
impl FakeActivity {
    pub fn new() -> Arc<Self> {
        Arc::new(FakeActivity::default())
    }
    pub fn rows(&self) -> Vec<Row> {
        self.rows.lock().unwrap().clone()
    }
    pub fn evs(&self) -> Vec<Ev> {
        self.rows().into_iter().map(|r| r.0).collect()
    }
}
impl Activity for FakeActivity {
    fn record(&self, ev: Ev, task: u32, act: u8, op: u8, res: u8) {
        self.rows.lock().unwrap().push((ev, task, act, op, res));
    }
}

/// Counts `fill` / `empty`; `filled` is the state after the last call.
#[derive(Default)]
pub struct FakeSwallow {
    pub filled: AtomicBool,
    pub fills: AtomicUsize,
    pub empties: AtomicUsize,
}
impl FakeSwallow {
    pub fn new() -> Arc<Self> {
        Arc::new(FakeSwallow::default())
    }
    pub fn is_filled(&self) -> bool {
        self.filled.load(Ordering::SeqCst)
    }
    pub fn fills(&self) -> usize {
        self.fills.load(Ordering::SeqCst)
    }
}
impl SwallowSet for FakeSwallow {
    fn fill(&self) {
        self.fills.fetch_add(1, Ordering::SeqCst);
        self.filled.store(true, Ordering::SeqCst);
    }
    fn empty(&self) {
        self.empties.fetch_add(1, Ordering::SeqCst);
        self.filled.store(false, Ordering::SeqCst);
    }
}

/// The 7a `Effects` fields, with the desk wired to the fakes. `busy` is what the desk asks "is a task running?".
pub struct Extras {
    pub writer: Arc<FakeWriter>,
    pub paster: Arc<FakePaster>,
    pub front: Arc<FakeFront>,
    pub act: Arc<FakeActivity>,
    pub swallow: Arc<FakeSwallow>,
    pub desk: Arc<Desk>,
}
impl Extras {
    pub fn new(clock: Arc<dyn Clock>, busy: Arc<dyn Fn() -> bool + Send + Sync>) -> Self {
        let (act, swallow) = (FakeActivity::new(), FakeSwallow::new());
        let desk = Desk::new(approval_cfg(), clock, swallow.clone(), act.clone(), busy);
        Extras { writer: FakeWriter::new(), paster: FakePaster::new(), front: FakeFront::new(), act, swallow, desk }
    }
}

/// The `Controls` the key watcher calls: records chords and stop requests; can panic on demand (H12).
pub struct FakeControls {
    pub chords: Mutex<Vec<(ChordKey, Instant)>>,
    pub stops: AtomicUsize,
    pub panic_on_stop: AtomicBool,
    pub panic_on_chord: AtomicBool,
    /// What `stop()` answers: true = something was stopped.
    pub stop_result: AtomicBool,
}
impl FakeControls {
    pub fn new() -> Arc<Self> {
        Arc::new(FakeControls {
            chords: Mutex::new(vec![]),
            stops: AtomicUsize::new(0),
            panic_on_stop: AtomicBool::new(false),
            panic_on_chord: AtomicBool::new(false),
            stop_result: AtomicBool::new(true),
        })
    }
}
impl Controls for FakeControls {
    fn chord(&self, k: ChordKey, began: Instant) {
        self.chords.lock().unwrap().push((k, began));
        if self.panic_on_chord.swap(false, Ordering::SeqCst) {
            panic!("fake controls: chord panics (test H12)");
        }
    }
    fn stop(&self) -> bool {
        self.stops.fetch_add(1, Ordering::SeqCst);
        if self.panic_on_stop.swap(false, Ordering::SeqCst) {
            panic!("fake controls: stop panics (test H12)");
        }
        self.stop_result.load(Ordering::SeqCst)
    }
}

// ---------- the rig ----------
pub struct Shown {
    pub at_ms: u64,
    pub lines: Vec<String>,
}
pub struct Rig {
    pub exec: Arc<Executor>,
    pub log: Arc<Log>,
    pub browser: Arc<FakeBrowser>,
    pub chrome: Arc<FakeChrome>,
    pub media: Arc<FakeMedia>,
    pub launcher: Arc<FakeLauncher>,
    pub catalog: Arc<FakeCatalog>,
    pub clock: Arc<FakeClock>,
    pub sleeps: Arc<Mutex<Vec<Duration>>>,
    /// Called with the index of every sleep (0-based); tests stop the task from here.
    pub sleep_hook: SleepHook,
    pub writer: Arc<FakeWriter>,
    pub paster: Arc<FakePaster>,
    pub front: Arc<FakeFront>,
    pub act: Arc<FakeActivity>,
    pub swallow: Arc<FakeSwallow>,
    pub desk: Arc<Desk>,
}
impl Rig {
    pub fn new() -> Self {
        Self::with(cfg(), FakeWall::india())
    }
    pub fn with(cfg: ExecConfig, wall: Arc<FakeWall>) -> Self {
        let log = Arc::new(Log::default());
        let browser = FakeBrowser::new(log.clone());
        let chrome = FakeChrome::new(log.clone());
        let media = Arc::new(FakeMedia::default());
        let launcher = Arc::new(FakeLauncher::default());
        let catalog = FakeCatalog::new(vec![app("Notes", false), app("Adobe Drive", false), app("Google Drive", false)]);
        let clock = FakeClock::new();
        let sleeps: Arc<Mutex<Vec<Duration>>> = Arc::new(Mutex::new(vec![]));
        let sleep_hook: SleepHook = Arc::new(Mutex::new(None));
        let (s2, c2, h2) = (sleeps.clone(), clock.clone(), sleep_hook.clone());
        let sleep: Arc<dyn Fn(Duration) + Send + Sync> = Arc::new(move |d| {
            let index = {
                let mut s = s2.lock().unwrap();
                s.push(d);
                s.len() - 1
            };
            c2.set(elapsed_ms(&c2) + d.as_millis() as u64);
            if let Some(h) = h2.lock().unwrap().as_ref() {
                h(index);
            }
        });
        let cell: Arc<Mutex<Option<std::sync::Weak<Executor>>>> = Arc::new(Mutex::new(None));
        let cell2 = cell.clone();
        let busy: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(move || cell2.lock().unwrap().as_ref().and_then(|w| w.upgrade()).is_some_and(|e| e.busy()));
        let x = Extras::new(clock.clone(), busy);
        let exec = Executor::new(
            Effects {
                browser: browser.clone(),
                chrome: chrome.clone(),
                media: media.clone(),
                apps: catalog.clone(),
                launcher: launcher.clone(),
                wall: wall.clone(),
                clock: clock.clone(),
                sleep,
                writer: x.writer.clone(),
                paster: x.paster.clone(),
                front: x.front.clone(),
                log: x.act.clone(),
                desk: x.desk.clone(),
            },
            cfg,
        );
        *cell.lock().unwrap() = Some(Arc::downgrade(&exec));
        Rig {
            exec,
            log,
            browser,
            chrome,
            media,
            launcher,
            catalog,
            clock,
            sleeps,
            sleep_hook,
            writer: x.writer,
            paster: x.paster,
            front: x.front,
            act: x.act,
            swallow: x.swallow,
            desk: x.desk,
        }
    }
    /// The task as the seam runs it: lines in, hold seconds out.
    pub fn plan(&self, steps: &[Step]) -> (u64, Vec<Shown>) {
        let shown: Mutex<Vec<Shown>> = Mutex::new(vec![]);
        let clock = self.clock.clone();
        let hold = self.exec.run_plan(steps, &|lines: Vec<Line>| {
            shown.lock().unwrap().push(Shown { at_ms: elapsed_ms(&clock), lines: lines.into_iter().map(|l| l.text).collect() });
        });
        (hold, shown.into_inner().unwrap())
    }
    pub fn run(&self, steps: &[Step]) -> TaskReport {
        self.exec.run(steps)
    }
    pub fn sleeps(&self) -> Vec<Duration> {
        self.sleeps.lock().unwrap().clone()
    }
    /// The pending approval is on screen; the press began `arm` ms after it was shown and is decided 50 ms later.
    pub fn press(&self, key: ChordKey, arm_ms: u64) -> Decision {
        let (id, _) = self.desk.parked().expect("an approval must be pending");
        self.desk.shown(id);
        let shown_at = elapsed_ms(&self.clock);
        let began = self.clock.at(shown_at + arm_ms);
        self.clock.set(shown_at + arm_ms + 50);
        self.desk.chord(key, began)
    }
    /// hotkey+Enter after the 700 ms re-arm: the grant.
    pub fn approve(&self) -> Grant {
        match self.press(ChordKey::Enter, 700) {
            Decision::Granted(g) => g,
            Decision::Skipped { .. } => panic!("expected Granted, got Skipped"),
            Decision::Ignored(w) => panic!("expected Granted, got Ignored({w:?})"),
        }
    }
    /// Runs the rest of a granted task the way the seam does (`PlanRunner::resume_plan`): the lines it shows.
    pub fn resume_shown(&self, g: Grant) -> Vec<Shown> {
        let shown: Mutex<Vec<Shown>> = Mutex::new(vec![]);
        let clock = self.clock.clone();
        match self.exec.resume_plan(g, &|lines: Vec<Line>| {
            shown.lock().unwrap().push(Shown { at_ms: elapsed_ms(&clock), lines: lines.into_iter().map(|l| l.text).collect() });
        }) {
            Ok(_) => {}
            Err(_) => panic!("resume_plan lost a race although no task was running"),
        }
        shown.into_inner().unwrap()
    }
    pub fn approve_and_resume_shown(&self) -> Vec<Shown> {
        self.resume_shown(self.approve())
    }
    /// Approve and run the rest of the task.
    pub fn approve_and_resume(&self) -> TaskReport {
        match self.exec.try_resume(self.approve()) {
            Ok(rep) => rep,
            Err(_) => panic!("try_resume lost a race although no task was running"),
        }
    }
    pub fn slept_total(&self) -> Duration {
        self.sleeps().iter().sum()
    }
}

/// Milliseconds the fake clock has advanced since it was made.
pub fn elapsed_ms(c: &FakeClock) -> u64 {
    use crate::so::hotkey::watcher::Clock;
    c.now().duration_since(c.base).as_millis() as u64
}

/// The lines of the last show, without a "Heard: ..." line (the sink adds that one).
pub fn last_body(shown: &[Shown]) -> Vec<String> {
    shown.last().map(|s| s.lines.iter().filter(|l| !l.starts_with("Heard: ")).cloned().collect()).unwrap_or_default()
}
pub fn all_lines(shown: &[Shown]) -> Vec<String> {
    shown.iter().flat_map(|s| s.lines.clone()).collect()
}

pub const PAIR_TEXT: &str = "Fix connection: pair the extension in Settings → General → Chrome extension";
pub const NOT_CONNECTED_TEXT: &str = "Fix connection: open Chrome and check the Smooth Operator extension is on";
pub const CONNECTING_TEXT: &str = "Connecting to Chrome…";
pub const BUSY_TEXT: &str = "Still working on the last task";
pub const YT_PLAYING: &str = "Playing on YouTube";
pub const CAL_SAVED_TEXT: &str = "Event saved in Google Calendar";
pub const CAL_INVITED_TEXT: &str = "Event saved; invitations sent";
pub const NO_VIDEO_TEXT: &str = "No playable video found for that search";
pub const TIMEOUT_TEXT: &str = "Chrome didn't finish loading: try again";
pub const LOGIN_TEXT: &str = "Google needs you in Chrome (sign-in or consent): finish it, then try again";
pub const NO_ACCESS_TEXT: &str = "Allow the Smooth Operator extension on YouTube and Google sites: chrome://extensions → Details → Site access";
pub const BLOCKED_TEXT: &str = "Blocked: handed back to you";
pub const STOPPED_TEXT: &str = "Stopped";
pub const DEADLINE_TEXT: &str = "Took too long: stopped";
pub const FAILED_TEXT: &str = "That step failed: try again";
pub const CHROME_MISSING_TEXT: &str = "Google Chrome not found: install it for web tasks";

// ---------- a SlowRouter that also returns steps, and a PlanRunner fake (seam tests) ----------
use crate::so::rules::{Reply, SlowRouter};

pub struct PlanBrain {
    pub reply: Mutex<Reply>,
    pub steps: Mutex<Vec<Step>>,
    pub delay: Mutex<Duration>,
    pub think_calls: AtomicUsize,
    pub plan_calls: AtomicUsize,
}
impl PlanBrain {
    pub fn new(reply: Reply, steps: Vec<Step>) -> Arc<Self> {
        Arc::new(PlanBrain {
            reply: Mutex::new(reply),
            steps: Mutex::new(steps),
            delay: Mutex::new(Duration::ZERO),
            think_calls: AtomicUsize::new(0),
            plan_calls: AtomicUsize::new(0),
        })
    }
}
impl SlowRouter for PlanBrain {
    fn wants(&self, text: &str) -> bool {
        text.split_whitespace().count() >= 2
    }
    fn think(&self, _text: &str, _stopped_at: Instant) -> Reply {
        self.think_calls.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(*self.delay.lock().unwrap());
        self.reply.lock().unwrap().clone()
    }
    fn think_plan(&self, _text: &str, _stopped_at: Instant) -> (Reply, Vec<Step>) {
        self.plan_calls.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(*self.delay.lock().unwrap());
        (self.reply.lock().unwrap().clone(), self.steps.lock().unwrap().clone())
    }
}

pub struct FakeRunner {
    pub calls: Mutex<Vec<Vec<Step>>>,
    pub lines: Mutex<Vec<Vec<Line>>>,
    pub hold: u64,
}
impl FakeRunner {
    pub fn new(lines: Vec<Vec<Line>>, hold: u64) -> Arc<Self> {
        Arc::new(FakeRunner { calls: Mutex::new(vec![]), lines: Mutex::new(lines), hold })
    }
    pub fn calls(&self) -> Vec<Vec<Step>> {
        self.calls.lock().unwrap().clone()
    }
}
impl PlanRunner for FakeRunner {
    fn run_plan(&self, steps: &[Step], show: &dyn Fn(Vec<Line>)) -> u64 {
        self.calls.lock().unwrap().push(steps.to_vec());
        for l in self.lines.lock().unwrap().clone() {
            show(l);
        }
        self.hold
    }
}

// ---------- 7a increment 3 seams: the panel side of approvals, a scripted `resume_plan`, `DeskControls` over a rig ----------
/// What `DeskControls` wrote to the panel, in order.
#[derive(Debug, Clone)]
pub enum UiEv {
    Review(u64, ReviewView),
    Lines(u64, Vec<Line>),
    Hide(u64, u64),
}
#[derive(Default)]
pub struct FakeUi {
    pub evs: Mutex<Vec<UiEv>>,
}
impl FakeUi {
    pub fn new() -> Arc<Self> {
        Arc::new(FakeUi::default())
    }
    pub fn evs(&self) -> Vec<UiEv> {
        self.evs.lock().unwrap().clone()
    }
    /// Every line text written, in order (reviews are not lines).
    pub fn texts(&self) -> Vec<String> {
        self.evs().into_iter().filter_map(|e| if let UiEv::Lines(_, l) = e { Some(l) } else { None }).flatten().map(|l| l.text).collect()
    }
    /// Every line written with its kind.
    pub fn lines(&self) -> Vec<Line> {
        self.evs().into_iter().filter_map(|e| if let UiEv::Lines(_, l) = e { Some(l) } else { None }).flatten().collect()
    }
    pub fn reviews(&self) -> Vec<(u64, ReviewView)> {
        self.evs().into_iter().filter_map(|e| if let UiEv::Review(o, v) = e { Some((o, v)) } else { None }).collect()
    }
    pub fn has(&self, text: &str) -> bool {
        self.texts().iter().any(|t| t == text)
    }
    pub fn hides(&self) -> Vec<(u64, u64)> {
        self.evs().into_iter().filter_map(|e| if let UiEv::Hide(o, s) = e { Some((o, s)) } else { None }).collect()
    }
    /// The owner id of the Lines write that carried `text`.
    pub fn owner_of(&self, text: &str) -> Option<u64> {
        self.evs().into_iter().find_map(|e| match e {
            UiEv::Lines(o, l) if l.iter().any(|x| x.text == text) => Some(o),
            _ => None,
        })
    }
}
impl ControlsUi for FakeUi {
    fn show_review(&self, owner: u64, view: ReviewView) {
        self.evs.lock().unwrap().push(UiEv::Review(owner, view));
    }
    fn show_lines(&self, owner: u64, lines: Vec<Line>) {
        self.evs.lock().unwrap().push(UiEv::Lines(owner, lines));
    }
    fn hide_after(&self, owner: u64, secs: u64) {
        self.evs.lock().unwrap().push(UiEv::Hide(owner, secs));
    }
    fn review_on_screen(&self) -> bool {
        true
    }
}

/// One scripted answer of `resume_plan`.
pub enum Resume {
    /// Show these lines, return this hold (seconds).
    Lines(Vec<&'static str>, u64),
    /// Lose the race: give the grant back.
    Lose,
}
/// A `PlanRunner` whose `resume_plan` is scripted and records what it was given.
/// (approval id, the draft in the grant, name of the calling thread).
pub type ResumeCall = (u64, Option<String>, Option<String>);
pub struct ScriptRunner {
    script: Mutex<VecDeque<Resume>>,
    /// (approval id, the draft in the grant, name of the calling thread) per `resume_plan` call.
    pub calls: Mutex<Vec<ResumeCall>>,
}
impl ScriptRunner {
    pub fn new() -> Arc<Self> {
        Arc::new(ScriptRunner { script: Mutex::new(VecDeque::new()), calls: Mutex::new(vec![]) })
    }
    pub fn push(&self, r: Resume) {
        self.script.lock().unwrap().push_back(r);
    }
    pub fn calls(&self) -> Vec<ResumeCall> {
        self.calls.lock().unwrap().clone()
    }
}
impl PlanRunner for ScriptRunner {
    fn run_plan(&self, _steps: &[Step], _show: &dyn Fn(Vec<Line>)) -> u64 {
        0
    }
    fn resume_plan(&self, g: Grant, show: &dyn Fn(Vec<Line>)) -> Result<u64, Grant> {
        self.calls.lock().unwrap().push((g.id(), g.parked().draft.clone(), std::thread::current().name().map(|s| s.to_string())));
        match self.script.lock().unwrap().pop_front().unwrap_or(Resume::Lines(vec!["Done"], 5)) {
            Resume::Lines(lines, hold) => {
                show(lines.into_iter().map(|t| Line::new(t, Kind::Info)).collect());
                Ok(hold)
            }
            Resume::Lose => Err(g),
        }
    }
}

/// The real `DeskControls` over a rig's executor and desk, with a fake panel (Fn hotkey).
pub fn controls_on(r: &Rig) -> (Arc<DeskControls>, Arc<FakeUi>) {
    let ui = FakeUi::new();
    let (e1, e2) = (r.exec.clone(), r.exec.clone());
    let c = DeskControls::new(
        r.desk.clone(),
        r.exec.clone() as Arc<dyn PlanRunner>,
        Arc::new(move || e1.stop()),
        Arc::new(move || e2.busy()),
        ui.clone(),
        Arc::new(|| HotkeyChoice::Fn),
    );
    (c, ui)
}
