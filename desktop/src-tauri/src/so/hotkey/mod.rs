// SPDX-License-Identifier: FSL-1.1-MIT
//! Hotkey: detector -> session -> watcher. Tests: `so/tests/hotkey_tests.rs`, `watcher_tests.rs`.
//! This module reads modifier flags and key codes only. It never logs, stores or sends key values;
//! only `TalkEvent`s leave it.

pub mod detector;
pub mod session;
pub mod watcher;

use super::panel::{Kind, Line, PanelOut, PanelPayload};
use super::safety::approval::SwallowSet;
use super::settings::{self, HotkeyChoice, Platform};
pub use detector::ESC_GAP;
use detector::{DetOut, Detector};
use handy_keys::{BlockingHotkeys, Hotkey, Key, KeyEvent, KeyboardListener, Modifiers};
use once_cell::sync::Lazy;
use session::{Mode, Session, TalkEvent};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tauri::AppHandle;
use watcher::{Clock, KeySource, Msg, SourceError, TalkSink};

/// Pure glue: Detector + Session. No threads, no clock reads. This is what `watcher::run` drives.
/// After a `Stopped(FreeTalk)` the engine calls `Detector::forget_tap` so the ending tap
/// cannot become the first tap of a new double-tap (T7).
pub struct Engine {
    detector: Detector,
    session: Session,
    /// Number of talks started since launch (the Nth `Started`).
    seq: u64,
    /// The running talk: its number and mode.
    talk: Option<(u64, Mode)>,
    /// When the press now in progress began (a chord reports it, so the desk can tell a press that began
    /// before the review was on screen).
    press_began: Option<Instant>,
    /// When the last plain Esc went down (two within `ESC_GAP` = stop).
    last_esc: Option<Instant>,
}

impl Engine {
    pub fn new(target: HotkeyChoice) -> Self {
        Engine {
            detector: Detector::new(target.modifier()),
            session: Session::new(),
            seq: 0,
            talk: None,
            press_began: None,
            last_esc: None,
        }
    }

    fn run_outs(&mut self, outs: Vec<detector::DetOut>, now: Instant) -> Vec<TalkEvent> {
        let mut events = Vec::new();
        for o in outs {
            match o {
                DetOut::Down => self.press_began = Some(now),
                DetOut::PlainEsc => {
                    // The 2nd Esc of a quick pair stops; the pair is used up, so a 3rd Esc starts a new one.
                    // (The detector drops auto-repeat downs of a held Esc, so this is two real presses.)
                    match self.last_esc.take() {
                        Some(first) if now.saturating_duration_since(first) <= ESC_GAP => events.push(TalkEvent::StopRequest),
                        _ => self.last_esc = Some(now),
                    }
                    continue;
                }
                _ => {}
            }
            if let Some(e) = self.session.on(o) {
                self.track(e);
                events.push(e);
            }
            if let DetOut::Chord(k) = o {
                events.push(TalkEvent::Chord(k, self.press_began.unwrap_or(now)));
            }
        }
        if events.contains(&TalkEvent::Stopped(Mode::FreeTalk)) {
            self.detector.forget_tap();
        }
        events
    }

    /// Keep the running talk's number and mode.
    fn track(&mut self, e: TalkEvent) {
        match e {
            TalkEvent::Started(mode) => {
                self.seq += 1;
                self.talk = Some((self.seq, mode));
            }
            TalkEvent::Stopped(_) | TalkEvent::Cancelled(_) => self.talk = None,
            TalkEvent::Armed | TalkEvent::Disarmed | TalkEvent::Chord(..) | TalkEvent::StopRequest => {}
        }
    }

    pub fn feed(&mut self, ev: &KeyEvent, now: Instant) -> Vec<TalkEvent> {
        // Esc x 2 must be two plain Esc presses in a row: any other key-down (or Esc with a modifier) breaks the pair.
        if ev.is_key_down && ev.key.is_some() && !(ev.key == Some(Key::Escape) && ev.modifiers.is_empty()) {
            self.last_esc = None;
        }
        let outs = self.detector.feed(ev, now);
        self.run_outs(outs, now)
    }

    pub fn tick(&mut self, now: Instant) -> Vec<TalkEvent> {
        let outs = self.detector.tick(now);
        self.run_outs(outs, now)
    }

    pub fn needs_tick(&self) -> bool {
        self.detector.needs_tick()
    }

    /// End the talk numbered `seq` (the Nth `Started` since launch) and return `[Stopped(mode)]`; go
    /// Idle and `forget_tap`. A `seq` that is not the current talk (a stale message), or no talk
    /// running -> empty. The later key release of that talk is then ignored.
    pub fn force_stop(&mut self, seq: u64) -> Vec<TalkEvent> {
        match self.talk {
            Some((n, mode)) if n == seq => {
                self.talk = None;
                self.session.end_talk();
                self.detector.forget_tap();
                vec![TalkEvent::Stopped(mode)]
            }
            _ => Vec::new(),
        }
    }

    /// The key source is gone or the app is quitting: end whatever is running (`Cancelled` or
    /// `Disarmed`) so the sink can close the microphone.
    pub fn reset(&mut self) -> Option<TalkEvent> {
        self.talk = None;
        self.session.reset()
    }

    /// New hotkey: fresh detector, session reset. Returns Cancelled if a talk was active.
    pub fn set_target(&mut self, target: HotkeyChoice) -> Option<TalkEvent> {
        self.detector = Detector::new(target.modifier());
        self.talk = None;
        self.session.reset()
    }
}

/// Clears the watcher's `alive` flag when dropped. (A "drop guard": Rust runs `drop` when the value goes
/// out of scope, which also happens while a panic unwinds.)
struct AliveGuard(Arc<AtomicBool>);

impl Drop for AliveGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Remembers whether `start` already succeeded (idempotent start) and holds the channel sender.
/// A watcher that has ended (key source failed) no longer counts as started, so `start` can retry.
pub struct Starter {
    running: Mutex<Option<(Sender<Msg>, Arc<AtomicBool>)>>,
}

impl Default for Starter {
    fn default() -> Self {
        Self::new()
    }
}

impl Starter {
    pub fn new() -> Self {
        Starter {
            running: Mutex::new(None),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<(Sender<Msg>, Arc<AtomicBool>)>> {
        // A poisoned lock (another thread panicked) still holds valid data here.
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// True only after a successful `start_with`, and while the watcher is still running.
    pub fn is_started(&self) -> bool {
        self.lock()
            .as_ref()
            .is_some_and(|(_, alive)| alive.load(Ordering::SeqCst))
    }

    /// Push a message into the watcher channel. False if not started (or the watcher ended).
    pub fn send(&self, msg: Msg) -> bool {
        match self.lock().as_ref() {
            Some((tx, alive)) if alive.load(Ordering::SeqCst) => tx.send(msg).is_ok(),
            _ => false,
        }
    }
}

pub const START_FAILED_TEXT: &str =
    "Key watcher could not start: check Accessibility/Input Monitoring";

/// Idempotent start. If already started: Ok, `make_source` is NOT called. Otherwise calls `make_source`;
/// on Err: shows ONE Warn line in the panel (non-empty text), stays not-started (so a retry works), returns Err.
/// On Ok: spawns forwarder + watcher thread, marks started.
pub fn start_with(
    starter: &Starter,
    initial: HotkeyChoice,
    make_source: &dyn Fn() -> Result<Box<dyn KeySource>, SourceError>,
    sink: Arc<dyn TalkSink>,
    panel: Arc<dyn PanelOut>,
    clock: Arc<dyn Clock>,
) -> Result<(), SourceError> {
    // The lock is held while the source is made, so two callers cannot both start.
    let mut guard = starter.lock();
    if guard
        .as_ref()
        .is_some_and(|(_, alive)| alive.load(Ordering::SeqCst))
    {
        return Ok(());
    }
    let source = match make_source() {
        Ok(s) => s,
        Err(e) => {
            panel.show(PanelPayload::new(vec![Line::new(
                START_FAILED_TEXT,
                Kind::Warn,
            )]));
            return Err(e);
        }
    };
    let fail = |panel: &Arc<dyn PanelOut>| {
        panel.show(PanelPayload::new(vec![Line::new(
            START_FAILED_TEXT,
            Kind::Warn,
        )]));
        SourceError
    };
    let (tx, rx) = channel();
    if watcher::try_spawn_forwarder(source, tx.clone()).is_err() {
        return Err(fail(&panel));
    }
    let alive = Arc::new(AtomicBool::new(true));
    let (alive_for_run, panel_for_run) = (alive.clone(), panel.clone());
    let spawned = std::thread::Builder::new()
        .name("so-hotkey-watcher".into())
        .spawn(move || {
            // Cleared when the loop ends for any reason, also a panic, so `start` can restart it.
            let _alive = AliveGuard(alive_for_run);
            watcher::run(rx, initial, sink, panel_for_run, clock);
        });
    if spawned.is_err() {
        return Err(fail(&panel));
    }
    *guard = Some((tx, alive));
    Ok(())
}

/// The real key source: the handy-keys listener (a global keyboard hook). It shares the one swallow set,
/// which is empty until an approval is pending.
struct ListenerSource(Mutex<KeyboardListener>);

impl KeySource for ListenerSource {
    fn recv(&self) -> Result<KeyEvent, SourceError> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .recv()
            .map_err(|_| SourceError)
    }
}

/// The real clock.
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

static STARTER: Lazy<Starter> = Lazy::new(Starter::new);

/// Start the key watcher (once). Called from `initialize_shortcuts`, the same moment Handy's own
/// shortcuts start, so the permission timing is the same. A failure is shown in the panel and a
/// later call retries.
pub fn start(app: &AppHandle, panel: Arc<dyn PanelOut>) {
    if STARTER.is_started() {
        return;
    }
    let initial = settings::load_hotkey(app, Platform::current());
    // Speech (step 2) when it is set up; the plain panel sink otherwise.
    let sink: Arc<dyn TalkSink> = super::stt::talk_sink().unwrap_or_else(|| {
        let app_for_sink = app.clone();
        Arc::new(super::panel::PanelSink::new(
            panel.clone(),
            Box::new(move || settings::load_hotkey(&app_for_sink, Platform::current())),
        ))
    });
    swallow_keys().set_target(initial);
    let make = || -> Result<Box<dyn KeySource>, SourceError> {
        // The listener blocks exactly what the one shared `swallow_set()` holds (the desk fills and empties it);
        // a restarted watcher gets the same set, never a fresh one.
        let listener = KeyboardListener::new_with_blocking(swallow_keys().handle()).map_err(|_| SourceError)?;
        Ok(Box::new(ListenerSource(Mutex::new(listener))))
    };
    let _ = start_with(&STARTER, initial, &make, sink, panel, Arc::new(SystemClock));
}

/// The keys the listener swallows (never lets reach the front app) while an approval is pending: exactly
/// {hotkey+Return, hotkey+KeypadEnter, hotkey+Escape}. Fn+Return arrives as KeypadEnter (spike Y4), hence
/// both Enter keys. Plain keys carry no hotkey flag and never match. Only the desk fills and empties it;
/// it follows the hotkey (`set_target`). One value for the whole app, shared with every watcher restart.
pub struct BlockingKeys {
    set: BlockingHotkeys,
    /// (the hotkey's modifier, whether the set is filled), under one lock so fill and retarget cannot interleave.
    state: Mutex<(Modifiers, bool)>,
    /// True if the last fill could not build one of the 3 hotkeys (the key would then reach the front app).
    incomplete: AtomicBool,
    /// The hotkey now in force, kept in memory so the panel text never reads the settings store on the watcher thread.
    choice: Mutex<HotkeyChoice>,
}

impl BlockingKeys {
    fn new(target: HotkeyChoice) -> Self {
        BlockingKeys {
            set: Arc::new(Mutex::new(std::collections::HashSet::new())),
            state: Mutex::new((target.modifier(), false)),
            incomplete: AtomicBool::new(false),
            choice: Mutex::new(target),
        }
    }

    /// The set the listener reads.
    fn handle(&self) -> BlockingHotkeys {
        self.set.clone()
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, (Modifiers, bool)> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Rewrites the shared set for the current state (call with the state lock held).
    fn apply(&self, st: &(Modifiers, bool)) {
        let mut set = self.set.lock().unwrap_or_else(|e| e.into_inner());
        set.clear();
        let mut missing = false;
        if st.1 {
            for key in [Key::Return, Key::KeypadEnter, Key::Escape] {
                match Hotkey::new(st.0, key) {
                    Ok(h) => {
                        set.insert(h);
                    }
                    Err(_) => missing = true,
                }
            }
        }
        self.incomplete.store(missing, Ordering::SeqCst);
    }

    /// True if the filled set is missing a key (building a hotkey failed). Never true for an empty set.
    pub fn incomplete(&self) -> bool {
        self.incomplete.load(Ordering::SeqCst)
    }

    /// The hotkey changed: a filled set is rebuilt for the new hotkey at once.
    pub fn set_target(&self, choice: HotkeyChoice) {
        *self.choice.lock().unwrap_or_else(|e| e.into_inner()) = choice;
        let mut st = self.lock_state();
        st.0 = choice.modifier();
        self.apply(&st);
    }

    /// Read-only view of what is swallowed now: (modifier, key) pairs, in a fixed order. Empty when not filled.
    pub fn entries(&self) -> Vec<(Modifiers, Key)> {
        let set = self.set.lock().unwrap_or_else(|e| e.into_inner());
        let mut v: Vec<(Modifiers, Key)> = set.iter().filter_map(|h| h.key.map(|k| (h.modifiers, k))).collect();
        v.sort_by_key(|(m, k)| (m.bits(), format!("{k:?}")));
        v
    }
}

impl SwallowSet for BlockingKeys {
    fn fill(&self) {
        let mut st = self.lock_state();
        st.1 = true;
        self.apply(&st);
    }

    fn empty(&self) {
        let mut st = self.lock_state();
        st.1 = false;
        self.apply(&st);
    }
}

static SWALLOW: Lazy<Arc<BlockingKeys>> = Lazy::new(|| Arc::new(BlockingKeys::new(HotkeyChoice::default_for(Platform::current()))));

/// The one shared `BlockingKeys` (the concrete type: tests read its `entries()`).
pub fn swallow_keys() -> Arc<BlockingKeys> {
    SWALLOW.clone()
}

/// The same value as a `SwallowSet` (what the desk takes): filled and emptied by the desk; follows `set_target`.
pub fn swallow_set() -> Arc<dyn SwallowSet> {
    swallow_keys()
}

/// The hotkey now in force (set at start and by `set_target`): what the approval review's key hint shows.
pub fn current_hotkey() -> HotkeyChoice {
    *swallow_keys().choice.lock().unwrap_or_else(|e| e.into_inner())
}

// Tests read `entries()` and the desk takes `swallow_set()`; this reference avoids a dead-code warning
// without an allow (same trick as `so/mod.rs`).
const _: () = {
    let _ = swallow_set;
    let _ = BlockingKeys::entries;
    let _ = BlockingKeys::incomplete;
};

/// Tell the running watcher about a new hotkey. False if it is not running (it will read the
/// stored choice when it starts).
pub fn set_target(choice: HotkeyChoice) -> bool {
    swallow_keys().set_target(choice);
    STARTER.send(Msg::SetTarget(choice))
}

/// Ask the watcher to end talk number `seq` (a talk timer ran out). False if it is not running.
pub fn force_stop(seq: u64) -> bool {
    STARTER.send(Msg::ForceStop(seq))
}

/// The app is quitting: stop the watcher and any running task (the process exit also closes the link socket).
pub fn shutdown() {
    crate::so::exec::stop_running();
    let _ = STARTER.send(Msg::Shutdown);
}
