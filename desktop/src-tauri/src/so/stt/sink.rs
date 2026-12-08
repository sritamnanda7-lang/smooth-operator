// SPDX-License-Identifier: FSL-1.1-MIT
//! SpeechSink: turns talk events into recording, transcription and panel text. Tests:
//! `so/tests/stt_tests.rs` (T1-T18, T27).
//!
//! Contract the tests check (details in draft/step-2-plan.md "Behaviour spec"):
//! - `on_event` only pushes `(event, talk_id)` into a channel and returns (<5 ms). One worker thread
//!   (`so-speech`) runs the recorder calls and preload in event order; each transcription runs on its
//!   own short-lived thread.
//! - `talk_id` goes up by 1 at every `Started`. `Armed`/`Disarmed` never write to the panel. Panel writes
//!   go through `TaggedPanel`, tagged with the talk id (newest talk owns the panel).
//! - Armed: model `Ready` -> `Transcriber::preload()` once, and (MIC_OPEN_AT = Down) `Recorder::start()`.
//!   Model `Missing`/`Downloading` -> nothing. A failed `start()` shows nothing yet; the Warn
//!   `MIC_FAILED_TEXT` is shown at `Started`.
//! - Disarmed / Cancelled: `Recorder::cancel()`, no transcribe. Cancelled also hides the panel.
//! - Started: model missing/downloading -> Warn `MODEL_MISSING_TEXT` / `MODEL_DOWNLOADING_TEXT`, mic never
//!   opened. Otherwise `panel::action_for(Started)` text; talk timers start (free-talk: silence + no-speech +
//!   60 s; push-to-talk: 60 s only), polling the injected clock every 100 ms; the end is requested once
//!   through `Stopper::force_stop(talk_id)`.
//! - Stopped: `Recorder::stop()`; no samples -> `DIDNT_CATCH_TEXT` and no transcribe; else
//!   `TRANSCRIBING_TEXT`, then `transcribe` -> `heard_line` (Info) / `DIDNT_CATCH_TEXT` (blank text) /
//!   `SPEECH_FAILED_TEXT` (Warn, no error detail). "Heard"/"Didn't catch" hides after `HEARD_SECS`.
use super::metrics;
use super::silence::{End, SilenceWatch};
use super::{HEARD_SECS, MIC_OPEN_AT, MicOpenAt};
use crate::so::hotkey::session::{Mode, TalkEvent};
use crate::so::hotkey::watcher::{Clock, TalkSink};
use crate::so::brain::metrics as brain_metrics;
use crate::so::rules::phrase::{match_command, FastCommand};
use crate::so::rules::router::NOTHING_TO_STOP_TEXT;
use crate::so::rules::{metrics as rules_metrics, PassThrough, PlanRunner, Route, SlowRouter, TranscriptRouter, THINKING_TEXT};
use crate::so::panel::{self, Kind, Line, PanelAction, PanelOut, PanelPayload, TaggedPanel};
use crate::so::safety::activity::{Activity, Ev};
use crate::so::safety::risk::{blocked_request, BLOCKED_TEXT};
use crate::so::safety::Controls;
use crate::so::settings::HotkeyChoice;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const MODEL_MISSING_TEXT: &str = "Speech model not downloaded: open Settings → Models";
pub const MODEL_DOWNLOADING_TEXT: &str = "Speech model still downloading";
pub const TRANSCRIBING_TEXT: &str = "Transcribing…";
pub const DIDNT_CATCH_TEXT: &str = "Didn't catch that";
pub const SPEECH_FAILED_TEXT: &str = "Speech failed: try again";
pub const MIC_FAILED_TEXT: &str = "Microphone could not start: check Settings → Privacy → Microphone";
pub const HEARD_PREFIX: &str = "Heard: ";
pub const STOPPED_TEXT: &str = "Stopped";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelState {
    Missing,
    Downloading,
    Ready,
}

/// Real = `AudioRecordingManager`. Errors are plain text and never shown to the user.
pub trait Recorder: Send + Sync {
    fn start(&self) -> Result<(), String>;
    /// Stops and returns the samples (16 kHz mono). `None` = nothing was recorded.
    fn stop(&self) -> Option<Vec<f32>>;
    /// Stops and drops the samples.
    fn cancel(&self);
}

/// Real = `TranscriptionManager`.
pub trait Transcriber: Send + Sync {
    fn downloaded(&self) -> ModelState;
    /// Start a background model load if none is loaded or running. Returns at once.
    fn preload(&self);
    /// Waits for a load in progress. Errors are plain text and never shown to the user.
    fn transcribe(&self, samples: Vec<f32>) -> Result<String, String>;
}

/// Last instant a speech frame passed the VAD.
pub trait SpeechTap: Send + Sync {
    fn last_speech(&self) -> Option<Instant>;
}

/// Asks the hotkey watcher to end talk number `seq` (real = `Msg::ForceStop(seq)`).
pub trait Stopper: Send + Sync {
    fn force_stop(&self, seq: u64);
}

/// Longest "Heard" line, prefix included.
const HEARD_MAX_CHARS: usize = 200;
/// How often a running talk checks the clock for its end.
const TIMER_POLL: Duration = Duration::from_millis(100);

/// The panel line for a transcript: `"Heard: "` + the text trimmed, control characters (and
/// newlines) turned into spaces, at most 200 chars in all; if cut, the last char is `…`.
/// Quotes, backslashes, `</script>` and U+2028 are kept (the panel's JS encoding handles them).
pub fn heard_line(text: &str) -> String {
    let clean: String = text
        .trim()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let line = format!("{HEARD_PREFIX}{clean}");
    if line.chars().count() <= HEARD_MAX_CHARS {
        return line;
    }
    let mut cut: String = line.chars().take(HEARD_MAX_CHARS - 1).collect();
    cut.push('…');
    cut
}

/// One talk event with its talk id and the time it reached the sink.
struct Job {
    event: TalkEvent,
    talk: u64,
    at: Instant,
    /// Real time the event reached the sink (`at` comes from the injected clock).
    arrived: Instant,
}

/// The "Listening" cue is dropped if the talk ended this long before the microphone was ready: it
/// would flash up for a talk that is already over. (Jitter between events is far smaller.)
const STALE_CUE_GRACE: Duration = Duration::from_millis(20);

/// What the microphone is doing, as the worker knows it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mic {
    Closed,
    Open,
    Failed,
}

pub struct SpeechSink {
    tx: Sender<Job>,
    /// Number of the newest talk of any kind: +1 at every `Started` and at every typed phrase. Shared
    /// with `Delivery` (an `Arc` is a shared pointer: both sides see the same counter).
    talk: Arc<AtomicU64>,
    /// Number of the live speech talk: set only at `Started`. Armed, Stopped and Cancelled use it, so a
    /// typed phrase (which takes a newer `talk` number) never renumbers a speech talk in progress.
    speech: Arc<AtomicU64>,
    clock: Arc<dyn Clock>,
    /// The typed-phrase input (debug builds) and `with_activity` use it.
    delivery: Arc<Delivery>,
}

/// Where a non-blank transcript goes (the seam): stale check, router, panel lines. One value is shared
/// by the speech worker and (debug builds) the typed-phrase input, so both take the same path.
struct Delivery {
    talk: Arc<AtomicU64>,
    clock: Arc<dyn Clock>,
    router: Arc<dyn TranscriptRouter>,
    /// The AI for talks the router passes through (step 4); `None` = steps 2 and 3 exactly.
    brain: Option<Arc<dyn SlowRouter>>,
    /// Step 6: runs a plan's steps. `None` = the step-4 "Plan, not run" lines.
    runner: Option<Arc<dyn PlanRunner>>,
    panel: Arc<TalkPanel>,
    /// 7a: where the sink's own events (a blocked request) are counted. Set once by `with_activity`.
    activity: OnceLock<Arc<dyn Activity>>,
    /// 7a: where a spoken "stop" and the key watcher's `Chord` / `StopRequest` go. Set once by `with_controls`.
    controls: OnceLock<Arc<dyn Controls>>,
}

impl Delivery {
    /// 1. A newer talk started since this one: drop the text (no routing, no panel write), outcome 7.
    ///    You must never get an action you cannot see on the panel.
    /// 2. Otherwise `router.route`; the panel shows "Heard: ..." plus the router's lines, then hides
    ///    after `HEARD_SECS`.
    /// 3. Passed through and the brain wants it (2+ words): "Heard" + "Thinking…" at once, the brain
    ///    thinks on this same talk thread, and a newer talk by then drops the reply (brain outcome 12);
    ///    else "Heard" + the reply lines, hidden after the reply's own hold time.
    fn deliver(&self, talk: u64, text: &str, stopped_at: Instant) {
        if self.talk.load(Ordering::SeqCst) > talk {
            let ms = self.clock.now().saturating_duration_since(stopped_at).as_millis() as u64;
            rules_metrics::fast_rule(7, ms);
            return;
        }
        let heard = Line::new(heard_line(text), Kind::Info);
        let mut lines = vec![heard.clone()];
        // The block list comes first: no fast rule, no brain, nothing runs (outcome 9).
        if blocked_request(text) {
            let ms = self.clock.now().saturating_duration_since(stopped_at).as_millis() as u64;
            rules_metrics::fast_rule(9, ms);
            if let Some(log) = self.activity.get() {
                log.record(Ev::Blocked, talk as u32, 0, 0, 0);
            }
            lines.push(Line::new(BLOCKED_TEXT, Kind::Warn));
            self.panel.show(talk, PanelPayload::new(lines));
            schedule_hide(&self.panel, talk);
            return;
        }
        // A spoken stop ("stop", "cancel", ...) goes straight to `Controls`, never to the brain (outcome 8).
        if let (Some(controls), Some(FastCommand::Stop)) = (self.controls.get(), match_command(text)) {
            let ms = self.clock.now().saturating_duration_since(stopped_at).as_millis() as u64;
            rules_metrics::fast_rule(8, ms);
            let stopped = controls.stop_quiet();
            lines.push(Line::new(if stopped { STOPPED_TEXT } else { NOTHING_TO_STOP_TEXT }, Kind::Info));
            self.panel.show(talk, PanelPayload::new(lines));
            schedule_hide(&self.panel, talk);
            return;
        }
        match self.router.route(text, stopped_at) {
            Route::Handled(extra) => lines.extend(extra),
            Route::PassThrough => {
                if let Some(brain) = self.brain.as_ref().filter(|b| b.wants(text)) {
                    self.think(brain.as_ref(), talk, text, stopped_at, heard);
                    return;
                }
            }
        }
        self.panel.show(talk, PanelPayload::new(lines));
        schedule_hide(&self.panel, talk);
    }

    /// The brain's part of `deliver`.
    fn think(&self, brain: &dyn SlowRouter, talk: u64, text: &str, stopped_at: Instant, heard: Line) {
        self.panel.show(talk, PanelPayload::new(vec![heard.clone(), Line::new(THINKING_TEXT, Kind::Info)]));
        let (reply, steps) = match self.runner {
            Some(_) => brain.think_plan(text, stopped_at),
            None => (brain.think(text, stopped_at), Vec::new()),
        };
        // Taken now, at write time (Q9), and before the stale check: a talk that starts after this is newer than
        // the reply and wins; one that started earlier is caught by the check.
        let owner = panel::next_owner();
        if self.talk.load(Ordering::SeqCst) > talk {
            let ms = self.clock.now().saturating_duration_since(stopped_at).as_millis() as u64;
            brain_metrics::brain(12, 0, ms, 0, 0, 0, &[]);
            return;
        }
        if let (Some(runner), false) = (self.runner.as_ref(), steps.is_empty()) {
            // The task runs on this talk thread; its lines go under "Heard", under the fresh owner (like the reply
            // below), so a review re-shown while the brain thought cannot make its progress or result drop.
            if let Some(c) = self.controls.get() {
                // Records which approval was pending before this task (S2). Never lets a panic reach the talk thread.
                let _ = catch_unwind(AssertUnwindSafe(|| c.task_started()));
            }
            let hold = runner.run_plan(&steps, &|lines: Vec<Line>| {
                let mut all = vec![heard.clone()];
                all.extend(lines);
                self.panel.tagged.show(owner, PanelPayload::new(all));
            });
            if let Some(c) = self.controls.get() {
                // A task that parked at an approval: its review goes up now (a newer owner, so the hide below
                // for this owner is dropped). Never lets a panic reach the talk thread.
                let _ = catch_unwind(AssertUnwindSafe(|| c.task_ended()));
            }
            schedule_hide_owner(&self.panel.tagged, owner, hold);
            return;
        }
        let mut lines = vec![heard];
        lines.extend(reply.lines);
        // The reply uses that fresh owner: a review re-shown while the brain thought is newer than this talk's own
        // owner, so a write under it would be dropped and the reply the user waited for lost.
        self.panel.tagged.show(owner, PanelPayload::new(lines));
        schedule_hide_owner(&self.panel.tagged, owner, reply.hold_secs);
    }
}

impl SpeechSink {
    /// Spawns the `so-speech` worker. `on_event` only queues; the worker does every recorder call
    /// and model-load start in event order, so a slow microphone can never hold up key timing.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        recorder: Arc<dyn Recorder>,
        transcriber: Arc<dyn Transcriber>,
        panel: Arc<dyn PanelOut>,
        clock: Arc<dyn Clock>,
        tap: Arc<dyn SpeechTap>,
        stopper: Arc<dyn Stopper>,
        hotkey: Box<dyn Fn() -> HotkeyChoice + Send + Sync>,
    ) -> Self {
        Self::with_router(recorder, transcriber, panel, clock, tap, stopper, hotkey, Arc::new(PassThrough))
    }

    /// Same as `new`, with a router for transcripts (`new` plugs in `PassThrough`).
    #[allow(clippy::too_many_arguments)]
    pub fn with_router(
        recorder: Arc<dyn Recorder>,
        transcriber: Arc<dyn Transcriber>,
        panel: Arc<dyn PanelOut>,
        clock: Arc<dyn Clock>,
        tap: Arc<dyn SpeechTap>,
        stopper: Arc<dyn Stopper>,
        hotkey: Box<dyn Fn() -> HotkeyChoice + Send + Sync>,
        router: Arc<dyn TranscriptRouter>,
    ) -> Self {
        Self::build(recorder, transcriber, panel, clock, tap, stopper, hotkey, router, None, None)
    }

    #[allow(clippy::too_many_arguments)]
    fn build(
        recorder: Arc<dyn Recorder>,
        transcriber: Arc<dyn Transcriber>,
        panel: Arc<dyn PanelOut>,
        clock: Arc<dyn Clock>,
        tap: Arc<dyn SpeechTap>,
        stopper: Arc<dyn Stopper>,
        hotkey: Box<dyn Fn() -> HotkeyChoice + Send + Sync>,
        router: Arc<dyn TranscriptRouter>,
        brain: Option<Arc<dyn SlowRouter>>,
        runner: Option<Arc<dyn PlanRunner>>,
    ) -> Self {
        let (tx, rx) = channel();
        let talk = Arc::new(AtomicU64::new(0));
        let panel = Arc::new(TalkPanel::new(Arc::new(TaggedPanel::new(panel))));
        let delivery = Arc::new(Delivery {
            talk: talk.clone(),
            clock: clock.clone(),
            router,
            brain,
            runner,
            panel: panel.clone(),
            activity: OnceLock::new(),
            controls: OnceLock::new(),
        });
        let worker = Worker {
            rec: recorder,
            tr: transcriber,
            panel,
            delivery: delivery.clone(),
            clock: clock.clone(),
            tap,
            stopper,
            hotkey,
            mic: Mic::Closed,
            ready_at: None,
            blocked: false,
            timer: None,
            rx,
            pending: VecDeque::new(),
        };
        // If the thread cannot start, events pile up unread: speech is off, the rest still works.
        let _ = std::thread::Builder::new()
            .name("so-speech".into())
            .spawn(move || worker.run());
        SpeechSink {
            tx,
            talk,
            speech: Arc::new(AtomicU64::new(0)),
            clock,
            delivery,
        }
    }

    /// Same as `with_router`, plus a brain for talks the router passes through (see `Delivery::deliver`).
    #[allow(clippy::too_many_arguments)]
    pub fn with_brain(
        recorder: Arc<dyn Recorder>,
        transcriber: Arc<dyn Transcriber>,
        panel: Arc<dyn PanelOut>,
        clock: Arc<dyn Clock>,
        tap: Arc<dyn SpeechTap>,
        stopper: Arc<dyn Stopper>,
        hotkey: Box<dyn Fn() -> HotkeyChoice + Send + Sync>,
        router: Arc<dyn TranscriptRouter>,
        brain: Arc<dyn SlowRouter>,
    ) -> Self {
        Self::build(recorder, transcriber, panel, clock, tap, stopper, hotkey, router, Some(brain), None)
    }

    /// Like `with_brain`, plus a plan runner: a brain plan with steps goes to `runner.run_plan`.
    #[allow(clippy::too_many_arguments)]
    pub fn with_runner(
        recorder: Arc<dyn Recorder>,
        transcriber: Arc<dyn Transcriber>,
        panel: Arc<dyn PanelOut>,
        clock: Arc<dyn Clock>,
        tap: Arc<dyn SpeechTap>,
        stopper: Arc<dyn Stopper>,
        hotkey: Box<dyn Fn() -> HotkeyChoice + Send + Sync>,
        router: Arc<dyn TranscriptRouter>,
        brain: Arc<dyn SlowRouter>,
        runner: Arc<dyn PlanRunner>,
    ) -> Self {
        Self::build(recorder, transcriber, panel, clock, tap, stopper, hotkey, router, Some(brain), Some(runner))
    }

    /// The one panel the controls share: `PanelUi` and the re-show on hide sit on it, so an approval's review and
    /// the talk's text go through the same owner rule.
    pub fn tagged_panel(&self) -> Arc<TaggedPanel> {
        self.delivery.panel.tagged.clone()
    }

    /// 7a: the activity log for the sink's own events (a blocked request: `Ev::Blocked`). Integers only.
    /// Without it nothing is counted. (`OnceLock` = a cell that can be filled once.)
    pub fn with_activity(self, a: Arc<dyn Activity>) -> Self {
        let _ = self.delivery.activity.set(a);
        self
    }

    /// 7a: where `Chord`, `StopRequest` and a spoken "stop" go. `Chord` and `StopRequest` reach `Controls`
    /// straight from `on_event` on the key watcher's thread (never through the `so-speech` queue, which may be
    /// busy), so they must not block. Without it they are ignored.
    pub fn with_controls(self, c: Arc<dyn Controls>) -> Self {
        let _ = self.delivery.controls.set(c);
        self
    }

    /// Debug builds only: a typed phrase enters as a new talk (talk id +1, `stopped_at` = now), then
    /// `deliver`, on its own thread so the caller returns at once. No "Listening" cue.
    #[cfg(debug_assertions)]
    pub fn inject_transcript(&self, text: String) {
        let talk = self.talk.fetch_add(1, Ordering::SeqCst) + 1;
        self.delivery.panel.begin(talk);
        let stopped_at = self.clock.now();
        let delivery = self.delivery.clone();
        let _ = std::thread::Builder::new()
            .name("so-inject".into())
            .spawn(move || delivery.deliver(talk, &text, stopped_at));
    }
}

// `new` (default router) is used by tests; the app builds its sink with `with_router`. Same trick as
// so/mod.rs: this reference avoids a dead-code warning without an allow.
const _: () = {
    let _ = SpeechSink::new;
};

impl TalkSink for SpeechSink {
    fn on_event(&self, event: TalkEvent) {
        // Key-watcher events for the safety layer: called here, on the watcher thread. A panic inside
        // `Controls` is caught (`catch_unwind`), so the key watcher keeps running.
        match event {
            TalkEvent::Chord(k, began) => {
                if let Some(c) = self.delivery.controls.get() {
                    let _ = catch_unwind(AssertUnwindSafe(|| c.chord(k, began)));
                }
                return;
            }
            TalkEvent::StopRequest => {
                if let Some(c) = self.delivery.controls.get() {
                    let _ = catch_unwind(AssertUnwindSafe(|| c.stop()));
                }
                return;
            }
            _ => {}
        }
        let talk = match event {
            TalkEvent::Started(_) => {
                let n = self.talk.fetch_add(1, Ordering::SeqCst) + 1;
                self.delivery.panel.begin(n);
                self.speech.store(n, Ordering::SeqCst);
                n
            }
            _ => self.speech.load(Ordering::SeqCst),
        };
        let _ = self.tx.send(Job { event, talk, at: self.clock.now(), arrived: Instant::now() });
    }
}

struct Worker {
    rec: Arc<dyn Recorder>,
    tr: Arc<dyn Transcriber>,
    panel: Arc<TalkPanel>,
    delivery: Arc<Delivery>,
    clock: Arc<dyn Clock>,
    tap: Arc<dyn SpeechTap>,
    stopper: Arc<dyn Stopper>,
    hotkey: Box<dyn Fn() -> HotkeyChoice + Send + Sync>,
    mic: Mic,
    /// When the microphone last delivered its first audio (`start` returned).
    ready_at: Option<Instant>,
    rx: Receiver<Job>,
    /// Events read ahead of time (to see whether a talk already ended).
    pending: VecDeque<Job>,
    /// The current talk could not start (no model, no mic): its Stopped does nothing.
    blocked: bool,
    /// Cancel flag of the running talk's timer thread.
    timer: Option<Arc<AtomicBool>>,
}

impl Worker {
    /// Blocks on `recv()` while idle, so it costs no CPU.
    fn run(mut self) {
        loop {
            let job = match self.pending.pop_front() {
                Some(job) => job,
                None => match self.rx.recv() {
                    Ok(job) => job,
                    Err(_) => break,
                },
            };
            self.handle(job);
        }
    }

    fn drain(&mut self) {
        while let Ok(job) = self.rx.try_recv() {
            self.pending.push_back(job);
        }
    }

    /// True if this talk's end (Stopped/Cancelled) reached us clearly before the microphone was ready.
    fn ended_before_ready(&mut self, talk: u64) -> bool {
        self.drain();
        let Some(ready) = self.ready_at else { return false };
        self.pending.iter().any(|j| {
            j.talk == talk
                && matches!(j.event, TalkEvent::Stopped(_) | TalkEvent::Cancelled(_))
                && ready.saturating_duration_since(j.arrived) > STALE_CUE_GRACE
        })
    }

    fn handle(&mut self, job: Job) {
        let Job { event, talk, at, .. } = job;
        match event {
            TalkEvent::Armed => self.armed(),
            TalkEvent::Disarmed => self.drop_mic(),
            TalkEvent::Started(mode) => self.started(mode, talk, at),
            TalkEvent::Stopped(_) => self.stopped(talk, at),
            TalkEvent::Cancelled(_) => {
                self.stop_timer();
                self.drop_mic();
                self.blocked = false;
                self.panel.hide(talk);
            }
            // 7a: the sink's `on_event` hands these to `Controls` before they reach this queue.
            TalkEvent::Chord(..) | TalkEvent::StopRequest => {}
        }
    }

    fn model_code(state: ModelState) -> u8 {
        match state {
            ModelState::Missing => 0,
            ModelState::Downloading => 1,
            ModelState::Ready => 2,
        }
    }

    fn open_mic(&mut self) {
        if self.mic == Mic::Open {
            self.rec.cancel();
        }
        self.mic = if self.rec.start().is_ok() { Mic::Open } else { Mic::Failed };
        self.ready_at = (self.mic == Mic::Open).then(Instant::now);
    }

    /// Cancel the recorder (drops the samples) if it was started.
    fn drop_mic(&mut self) {
        if self.mic != Mic::Closed {
            self.rec.cancel();
            self.mic = Mic::Closed;
        }
    }

    fn stop_timer(&mut self) {
        if let Some(flag) = self.timer.take() {
            flag.store(true, Ordering::SeqCst);
        }
    }

    /// A clean press: start loading the model and (default) open the microphone, so nothing said
    /// right after the press is lost. Nothing is shown; the press may still turn out to be a tap.
    fn armed(&mut self) {
        self.stop_timer();
        self.blocked = false;
        if self.tr.downloaded() != ModelState::Ready {
            return;
        }
        self.tr.preload();
        if MIC_OPEN_AT == MicOpenAt::Down {
            self.open_mic();
        }
    }

    fn started(&mut self, mode: Mode, talk: u64, at: Instant) {
        self.stop_timer();
        self.blocked = false;
        let warn = match self.tr.downloaded() {
            ModelState::Missing => Some(MODEL_MISSING_TEXT),
            ModelState::Downloading => Some(MODEL_DOWNLOADING_TEXT),
            ModelState::Ready => {
                // Opens here when `MIC_OPEN_AT` says so, or as a safety net if `Armed` did not.
                if MIC_OPEN_AT == MicOpenAt::Started || self.mic == Mic::Closed {
                    self.open_mic();
                }
                (self.mic == Mic::Failed).then_some(MIC_FAILED_TEXT)
            }
        };
        if let Some(text) = warn {
            self.drop_mic();
            self.blocked = true;
            self.panel.show(talk, one_line(text, Kind::Warn));
            return;
        }
        // The cue ("Listening") appears only now, when the microphone is delivering audio (`start`
        // returned), never earlier. If the talk already ended before that, no cue at all.
        if self.ended_before_ready(talk) {
            return;
        }
        let hotkey = (self.hotkey)();
        match panel::action_for(TalkEvent::Started(mode), hotkey) {
            // A review on screen keeps the panel: the talk still runs, the cue is skipped (hold, then Enter approves).
            PanelAction::Show(_) | PanelAction::ShowThenHide(..) if self.panel.review_on_screen() => {}
            PanelAction::Show(p) | PanelAction::ShowThenHide(p, _) => self.panel.show(talk, p),
            PanelAction::Hide => self.panel.hide(talk),
            PanelAction::Ignore => {}
        }
        self.start_timer(mode, talk, at);
    }

    /// Free-talk: silence, no-speech and 60 s limits. Push-to-talk: the 60 s limit only. The end is
    /// asked for once, through the stopper (which tells the key watcher), then the thread exits.
    fn start_timer(&mut self, mode: Mode, talk: u64, started: Instant) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.timer = Some(cancel.clone());
        let (clock, tap, stopper) = (self.clock.clone(), self.tap.clone(), self.stopper.clone());
        let _ = std::thread::Builder::new().name("so-talk-timer".into()).spawn(move || loop {
            std::thread::sleep(TIMER_POLL);
            if cancel.load(Ordering::SeqCst) {
                return;
            }
            let end = SilenceWatch::decide(started, tap.last_speech(), clock.now());
            let wanted = match (mode, end) {
                (_, Some(End::MaxLen)) => Some(2),
                (Mode::FreeTalk, Some(End::Silence)) => Some(0),
                (Mode::FreeTalk, Some(End::NoSpeech)) => Some(1),
                _ => None,
            };
            if let Some(reason) = wanted {
                metrics::timer_end(reason);
                stopper.force_stop(talk);
                return;
            }
        });
    }

    fn stopped(&mut self, talk: u64, stopped_at: Instant) {
        self.stop_timer();
        let state = self.tr.downloaded();
        if self.blocked || self.mic != Mic::Open {
            // The warning from Started is on screen; let it go after a moment.
            self.blocked = false;
            self.mic = Mic::Closed;
            schedule_hide(&self.panel, talk);
            return;
        }
        let samples = self.rec.stop();
        self.mic = Mic::Closed;
        let Some(samples) = samples.filter(|s| !s.is_empty()) else {
            self.panel.show(talk, one_line(DIDNT_CATCH_TEXT, Kind::Info));
            schedule_hide(&self.panel, talk);
            return;
        };
        self.panel.show(talk, one_line(TRANSCRIBING_TEXT, Kind::Info));
        let (tr, panel, delivery) = (self.tr.clone(), self.panel.clone(), self.delivery.clone());
        let spawned = std::thread::Builder::new().name("so-transcribe".into()).spawn(move || {
            let started = Instant::now();
            let result = tr.transcribe(samples);
            let ms = started.elapsed().as_millis() as u64;
            let blank = matches!(&result, Ok(t) if t.trim().is_empty());
            let chars = result.as_ref().map_or(0, |t| t.chars().count());
            metrics::transcribed(ms, if blank { 0 } else { chars }, Self::model_code(state), result.is_ok());
            match result {
                // Non-blank text goes through the seam: stale check, router, "Heard: ..." panel.
                Ok(text) if !blank => delivery.deliver(talk, &text, stopped_at),
                other => {
                    let payload = match other {
                        Ok(_) => one_line(DIDNT_CATCH_TEXT, Kind::Info),
                        Err(_) => one_line(SPEECH_FAILED_TEXT, Kind::Warn),
                    };
                    panel.show(talk, payload);
                    schedule_hide(&panel, talk);
                }
            }
        });
        if spawned.is_err() {
            self.panel.show(talk, one_line(SPEECH_FAILED_TEXT, Kind::Warn));
            schedule_hide(&self.panel, talk);
        }
    }
}

fn one_line(text: &str, kind: Kind) -> PanelPayload {
    PanelPayload::new(vec![Line::new(text, kind)])
}

/// Hide the panel after `HEARD_SECS`. The tagged panel drops it if a newer talk owns the panel.
fn schedule_hide(panel: &Arc<TalkPanel>, talk: u64) {
    schedule_hide_after(panel, talk, HEARD_SECS);
}

/// Hides the panel for `talk` after `secs` (ignored if a newer talk owns the panel by then).
fn schedule_hide_after(panel: &Arc<TalkPanel>, talk: u64, secs: u64) {
    let panel = panel.clone();
    in_secs(secs, move || panel.hide(talk));
}

/// Hides the panel for `owner` after `secs` (ignored if something newer owns the panel by then).
fn schedule_hide_owner(panel: &Arc<TaggedPanel>, owner: u64, secs: u64) {
    let panel = panel.clone();
    in_secs(secs, move || panel.hide(owner));
}

/// Runs `job` on a short named thread after `secs` (alive only for the delay, so nothing idles).
fn in_secs(secs: u64, job: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().name("so-panel-hide".into()).spawn(move || {
        std::thread::sleep(Duration::from_secs(secs));
        job();
    });
}

/// The sink's view of the one `TaggedPanel`. A talk keeps its small number for the key watcher and the stale checks
/// (`Stopper::force_stop(talk)`), but its panel writes use an owner id from `panel::next_owner`, the same counter the
/// approval controls use, so a talk that starts after a review or a note is newer than it and is never dropped.
struct TalkPanel {
    tagged: Arc<TaggedPanel>,
    /// The last few (talk, owner) pairs. An older talk is not in it and writes with owner 0, which the panel drops.
    owners: Mutex<VecDeque<(u64, u64)>>,
}

/// How many talks' owners are remembered (a talk is current for seconds; a reply may outlive two or three newer ones).
const OWNER_MEMORY: usize = 16;

impl TalkPanel {
    fn new(tagged: Arc<TaggedPanel>) -> Self {
        TalkPanel { tagged, owners: Mutex::new(VecDeque::new()) }
    }

    /// A talk starts (or a phrase is typed): it takes the next owner id.
    fn begin(&self, talk: u64) {
        let owner = panel::next_owner();
        let mut owners = self.owners.lock().unwrap_or_else(|e| e.into_inner());
        owners.push_back((talk, owner));
        while owners.len() > OWNER_MEMORY {
            owners.pop_front();
        }
    }

    /// Talk 0 (nothing started yet) and talks older than the memory write as owner 0.
    fn owner_of(&self, talk: u64) -> u64 {
        let owners = self.owners.lock().unwrap_or_else(|e| e.into_inner());
        owners.iter().rev().find(|(t, _)| *t == talk).map_or(0, |(_, o)| *o)
    }

    /// A review is the thing on screen (the "Listening" cue must not cover it).
    fn review_on_screen(&self) -> bool {
        self.tagged.review_on_screen()
    }

    fn show(&self, talk: u64, payload: PanelPayload) {
        self.tagged.show(self.owner_of(talk), payload);
    }

    fn hide(&self, talk: u64) {
        self.tagged.hide(self.owner_of(talk));
    }
}
