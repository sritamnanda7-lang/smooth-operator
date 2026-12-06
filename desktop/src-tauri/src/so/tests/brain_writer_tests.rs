// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 7a increment 4 (Rust side), O1 rows that need the writer: `draft_format`, `BrainWriter` (one `ReplyFormat::Text`
//! call through the plan `Brain`, sharing its in-flight slot, 120/h limit and one key store) and `with_retry_until`.
//! Plan: draft/step-7a-plan.md (i) Docs, O1, O7, R1-R3, FQ14. Fakes only: a recording provider, in-memory keys, a fake clock.
use super::brain_support::{key, FailStore, Gate, GEMINI_KEY, CLAUDE_KEY, PLAN_OK};
use super::rules_support::FakeClock;
use crate::so::brain::brain::{Brain, BrainChoice, Limits};
use crate::so::brain::draft::{draft_format, BrainWriter, DraftError, Writer, DEFAULT_WORDS, DRAFT_TOTAL, MAX_WORDS};
use crate::so::brain::http::{with_retry_until, RetryPolicy, RETRY};
use crate::so::brain::keys::{ApiKey, KeyError, KeyStore, MemoryKeyStore, TimedKeys};
use crate::so::brain::provider::{BrainRequest, Provider, ProviderError, ProviderId, ReplyFormat};
use crate::so::rules::SlowRouter;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const SEC: Duration = Duration::from_secs(1);
const ESSAY: &str = "The causes of WWII were many.";
const TOPIC: &str = "causes of WWII";
const SAY: &str = "play blinding lights on youtube";
const IN_FLIGHT_LINE: &str = "Still thinking about the last one";
const HOUR_LINE: &str = "AI limit for this hour reached";
const FQ14: &str = "Allow Keychain access in the dialog, then try again";

fn text(max_tokens: u32) -> ReplyFormat {
    ReplyFormat::Text { max_tokens, total: Duration::from_secs(35) }
}

// ---------- draft_format ----------
#[test]
fn o1_constants() {
    assert_eq!(DEFAULT_WORDS, 300);
    assert_eq!(MAX_WORDS, 2_000);
    assert_eq!(DRAFT_TOTAL, Duration::from_secs(35));
}

#[test]
fn o1_draft_format_values() {
    // (words asked, max_tokens): 0 = the default 300; above 2,000 is clamped to 2,000.
    for (words, tokens) in [(0u16, 800u32), (1, 202), (300, 800), (2_000, 4_200), (2_001, 4_200), (65_535, 4_200)] {
        assert_eq!(draft_format(words), ReplyFormat::Text { max_tokens: tokens, total: Duration::from_secs(35) }, "words={words}");
    }
}

#[test]
fn o1_draft_format_never_exceeds_the_4500_token_cap_and_is_monotonic() {
    let mut last = 0;
    for words in (0u16..=u16::MAX).step_by(7).chain([u16::MAX]) {
        match draft_format(words) {
            ReplyFormat::Text { max_tokens, total } => {
                assert!(max_tokens <= 4_500, "words={words}: {max_tokens}");
                assert!(max_tokens >= 202, "words={words}");
                assert!(max_tokens >= last || words == 0, "words={words}");
                assert_eq!(total, DRAFT_TOTAL);
                if words > 0 {
                    last = max_tokens;
                }
            }
            other => panic!("words={words}: not a Text format: {other:?}"),
        }
    }
}

// ---------- the rig ----------
/// A provider that records every request (format included) and answers from a script; it can hold calls at a gate
/// and move the fake clock while "calling".
struct Fmt {
    id: ProviderId,
    queue: Mutex<VecDeque<Result<String, ProviderError>>>,
    fallback: Mutex<Result<String, ProviderError>>,
    calls: Mutex<Vec<(ReplyFormat, String, String, String)>>, // format, system, user, key
    gate: Mutex<Option<Arc<Gate>>>,
    clock_jump_ms: Mutex<Option<(Arc<FakeClock>, u64)>>,
}
impl Fmt {
    fn new(id: ProviderId, fallback: Result<String, ProviderError>) -> Arc<Self> {
        Arc::new(Fmt {
            id,
            queue: Mutex::new(VecDeque::new()),
            fallback: Mutex::new(fallback),
            calls: Mutex::new(vec![]),
            gate: Mutex::new(None),
            clock_jump_ms: Mutex::new(None),
        })
    }
    fn then(&self, r: Result<String, ProviderError>) {
        self.queue.lock().unwrap().push_back(r);
    }
    fn count(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
    fn formats(&self) -> Vec<ReplyFormat> {
        self.calls.lock().unwrap().iter().map(|c| c.0).collect()
    }
}
impl Provider for Fmt {
    fn id(&self) -> ProviderId {
        self.id
    }
    fn ask(&self, req: &BrainRequest, _model: &str, k: &ApiKey) -> Result<String, ProviderError> {
        self.calls.lock().unwrap().push((req.format, req.system.to_string(), req.user.clone(), k.expose().to_string()));
        let jump = self.clock_jump_ms.lock().unwrap().clone();
        if let Some((c, ms)) = jump {
            c.set(ms);
        }
        let gate = self.gate.lock().unwrap().clone();
        if let Some(g) = gate {
            g.wait_open();
        }
        let next = self.queue.lock().unwrap().pop_front();
        next.unwrap_or_else(|| self.fallback.lock().unwrap().clone())
    }
    fn check_key(&self, _k: &ApiKey) -> Result<(), ProviderError> {
        Ok(())
    }
}

struct W {
    brain: Arc<Brain>,
    writer: BrainWriter,
    gemini: Arc<Fmt>,
    claude: Arc<Fmt>,
    clock: Arc<FakeClock>,
    sleeps: Arc<Mutex<Vec<Duration>>>,
    choice: Arc<Mutex<ProviderId>>,
}
impl W {
    fn new() -> Self {
        Self::over(None, Limits { max_in_flight: 2, max_per_hour: 120 })
    }
    fn with_limits(l: Limits) -> Self {
        Self::over(None, l)
    }
    fn over(store: Option<Arc<dyn KeyStore>>, limits: Limits) -> Self {
        let gemini = Fmt::new(ProviderId::Gemini, Ok(ESSAY.to_string()));
        let claude = Fmt::new(ProviderId::Claude, Ok(ESSAY.to_string()));
        let store: Arc<dyn KeyStore> = store.unwrap_or_else(|| {
            let m = Arc::new(MemoryKeyStore::new());
            m.set(ProviderId::Gemini, &key(GEMINI_KEY)).unwrap();
            m.set(ProviderId::Claude, &key(CLAUDE_KEY)).unwrap();
            m
        });
        let clock = FakeClock::new();
        let sleeps: Arc<Mutex<Vec<Duration>>> = Arc::new(Mutex::new(vec![]));
        let s2 = sleeps.clone();
        let choice = Arc::new(Mutex::new(ProviderId::Gemini));
        let c2 = choice.clone();
        let brain = Arc::new(Brain::new(
            vec![claude.clone() as Arc<dyn Provider>, gemini.clone() as Arc<dyn Provider>],
            store,
            Arc::new(move || {
                let p = *c2.lock().unwrap();
                BrainChoice { provider: p, model: if p == ProviderId::Gemini { "gemini-3.5-flash-lite".into() } else { "claude-haiku-5-5".into() } }
            }),
            clock.clone(),
            Arc::new(move |d| s2.lock().unwrap().push(d)),
            limits,
        ));
        let writer = BrainWriter::new(brain.clone());
        W { brain, writer, gemini, claude, clock, sleeps, choice }
    }
    fn sleeps(&self) -> Vec<Duration> {
        self.sleeps.lock().unwrap().clone()
    }
    fn plan_lines(&self) -> Vec<String> {
        self.brain.think(SAY, self.clock.at(0)).lines.iter().map(|l| l.text.clone()).collect()
    }
}

fn wait_entered(g: &Gate, n: usize) {
    let t = Instant::now();
    while g.entered.load(Ordering::SeqCst) < n {
        assert!(t.elapsed() < Duration::from_secs(5), "the call never reached the provider");
        thread::sleep(Duration::from_millis(5));
    }
}

// ---------- BrainWriter: the request ----------
#[test]
fn o1_a_draft_is_one_text_call_with_the_format_from_draft_format() {
    for (words, tokens) in [(0u16, 800u32), (1, 202), (300, 800), (2_000, 4_200), (2_001, 4_200), (65_535, 4_200)] {
        let w = W::new();
        assert_eq!(w.writer.draft(TOPIC, words), Ok(ESSAY.to_string()), "words={words}");
        assert_eq!(w.gemini.formats(), vec![text(tokens)], "words={words}");
        assert_eq!(w.claude.count(), 0, "only the chosen provider is called");
        assert!(w.sleeps().is_empty());
    }
}

#[test]
fn o1_the_draft_goes_to_the_chosen_provider_with_its_key_and_the_topic() {
    let w = W::new();
    *w.choice.lock().unwrap() = ProviderId::Claude;
    assert_eq!(w.writer.draft(TOPIC, 300), Ok(ESSAY.to_string()));
    assert_eq!(w.gemini.count(), 0);
    let calls = w.claude.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, draft_format(300));
    assert!(!calls[0].1.is_empty(), "a system prompt");
    assert!(calls[0].2.contains(TOPIC), "the topic reaches the AI: {:?}", calls[0].2);
    assert_eq!(calls[0].3, CLAUDE_KEY);
}

#[test]
fn o1_a_plan_call_after_a_draft_still_uses_the_plan_format() {
    let w = W::new();
    assert_eq!(w.writer.draft(TOPIC, 10), Ok(ESSAY.to_string()));
    w.gemini.then(Ok(PLAN_OK.to_string()));
    let lines = w.plan_lines();
    assert!(!lines.is_empty());
    assert_eq!(w.gemini.formats(), vec![draft_format(10), ReplyFormat::Plan]);
}

// ---------- BrainWriter: error mapping ----------
#[test]
fn o7_provider_errors_map_to_draft_errors() {
    for (e, want) in [
        (ProviderError::KeyInvalid, DraftError::KeyInvalid),
        (ProviderError::Offline, DraftError::Offline),
        (ProviderError::Timeout, DraftError::Timeout),
        (ProviderError::BadReply, DraftError::BadReply),
    ] {
        let w = W::new();
        w.gemini.then(Err(e.clone()));
        assert_eq!(w.writer.draft(TOPIC, 300), Err(want), "{e:?}");
        // the slot was given back: the next draft is not Busy
        assert_eq!(w.writer.draft(TOPIC, 300), Ok(ESSAY.to_string()), "{e:?}: next draft");
    }
}

#[test]
fn o7_no_key_is_no_key_and_no_provider_call() {
    let w = W::over(Some(Arc::new(MemoryKeyStore::new())), Limits { max_in_flight: 2, max_per_hour: 120 });
    assert_eq!(w.writer.draft(TOPIC, 300), Err(DraftError::NoKey));
    assert_eq!(w.gemini.count() + w.claude.count(), 0);
}

#[test]
fn o7_a_keychain_that_fails_or_waits_is_keychain_and_no_provider_call() {
    for e in [KeyError::Waiting, KeyError::Locked, KeyError::Denied, KeyError::Backend] {
        let w = W::over(Some(Arc::new(FailStore(e))), Limits { max_in_flight: 2, max_per_hour: 120 });
        assert_eq!(w.writer.draft(TOPIC, 300), Err(DraftError::Keychain), "{e:?} (Waiting is the FQ14 text in the executor)");
        assert_eq!(w.gemini.count() + w.claude.count(), 0, "{e:?}");
    }
}

#[test]
fn o7_server_errors_are_retried_once_after_one_second_then_fail() {
    let w = W::new();
    w.gemini.then(Err(ProviderError::Server(503)));
    assert_eq!(w.writer.draft(TOPIC, 300), Ok(ESSAY.to_string()), "the retry succeeds");
    assert_eq!((w.gemini.count(), w.sleeps()), (2, vec![RETRY.backoff]));

    let w = W::new();
    w.gemini.then(Err(ProviderError::Server(503)));
    w.gemini.then(Err(ProviderError::Server(503)));
    let r = w.writer.draft(TOPIC, 300);
    assert!(r.is_err(), "{r:?}");
    assert_eq!(w.gemini.count(), 2, "one retry, no more");
}

#[test]
fn o1_a_5xx_is_not_retried_when_the_35_second_budget_is_spent() {
    let w = W::new();
    // the first call "takes" 34.5 s on the fake clock: a 1 s wait would end after the 35 s total
    *w.gemini.clock_jump_ms.lock().unwrap() = Some((w.clock.clone(), 34_500));
    w.gemini.then(Err(ProviderError::Server(503)));
    let r = w.writer.draft(TOPIC, 300);
    assert!(r.is_err(), "{r:?}");
    assert_eq!(w.gemini.count(), 1, "no retry without time");
    assert!(w.sleeps().is_empty());
}

#[test]
fn o1_a_5xx_is_retried_when_time_is_left() {
    let w = W::new();
    *w.gemini.clock_jump_ms.lock().unwrap() = Some((w.clock.clone(), 20_000));
    w.gemini.then(Err(ProviderError::Server(503)));
    assert_eq!(w.writer.draft(TOPIC, 300), Ok(ESSAY.to_string()));
    assert_eq!(w.gemini.count(), 2);
}

// ---------- BrainWriter: shared slot and limit ----------
#[test]
fn o1_a_draft_while_a_plan_call_is_in_flight_is_busy_when_the_slot_is_taken() {
    let w = Arc::new(W::with_limits(Limits { max_in_flight: 1, max_per_hour: 120 }));
    let gate = Arc::new(Gate::default());
    *w.gemini.gate.lock().unwrap() = Some(gate.clone());
    w.gemini.then(Ok(PLAN_OK.to_string()));
    let w2 = w.clone();
    let plan = thread::spawn(move || w2.plan_lines());
    wait_entered(&gate, 1);
    assert_eq!(w.writer.draft(TOPIC, 300), Err(DraftError::Busy));
    assert_eq!(w.gemini.count(), 1, "the refused draft made no call");
    gate.release();
    assert!(!plan.join().unwrap().is_empty());
    assert_eq!(w.writer.draft(TOPIC, 300), Ok(ESSAY.to_string()), "the slot came back");
}

#[test]
fn o1_a_plan_call_while_a_draft_is_in_flight_is_refused_when_the_slot_is_taken() {
    let w = Arc::new(W::with_limits(Limits { max_in_flight: 1, max_per_hour: 120 }));
    let gate = Arc::new(Gate::default());
    *w.gemini.gate.lock().unwrap() = Some(gate.clone());
    let w2 = w.clone();
    let draft = thread::spawn(move || w2.writer.draft(TOPIC, 300));
    wait_entered(&gate, 1);
    assert_eq!(w.plan_lines(), vec![IN_FLIGHT_LINE.to_string()]);
    assert_eq!(w.gemini.count(), 1);
    gate.release();
    assert_eq!(draft.join().unwrap(), Ok(ESSAY.to_string()));
}

#[test]
fn o1_two_drafts_at_once_with_one_slot_the_second_is_busy() {
    let w = Arc::new(W::with_limits(Limits { max_in_flight: 1, max_per_hour: 120 }));
    let gate = Arc::new(Gate::default());
    *w.gemini.gate.lock().unwrap() = Some(gate.clone());
    let w2 = w.clone();
    let first = thread::spawn(move || w2.writer.draft(TOPIC, 300));
    wait_entered(&gate, 1);
    assert_eq!(w.writer.draft(TOPIC, 300), Err(DraftError::Busy));
    gate.release();
    assert_eq!(first.join().unwrap(), Ok(ESSAY.to_string()));
}

#[test]
fn o1_drafts_count_against_the_same_hourly_limit_as_plans() {
    let w = W::with_limits(Limits { max_in_flight: 2, max_per_hour: 3 });
    w.gemini.then(Ok(PLAN_OK.to_string()));
    assert!(!w.plan_lines().is_empty());
    assert_eq!(w.writer.draft(TOPIC, 300), Ok(ESSAY.to_string()));
    assert_eq!(w.writer.draft(TOPIC, 300), Ok(ESSAY.to_string()));
    assert_eq!(w.writer.draft(TOPIC, 300), Err(DraftError::Limit), "the 4th call in the hour");
    assert_eq!(w.plan_lines(), vec![HOUR_LINE.to_string()], "a plan is refused by the same count");
    assert_eq!(w.gemini.count(), 3);
    w.clock.set(3_600_000);
    assert_eq!(w.writer.draft(TOPIC, 300), Ok(ESSAY.to_string()), "an hour later the window has moved");
}

#[test]
fn o1_a_draft_at_the_limit_made_by_drafts_alone_is_refused() {
    let w = W::with_limits(Limits { max_in_flight: 2, max_per_hour: 1 });
    assert_eq!(w.writer.draft(TOPIC, 300), Ok(ESSAY.to_string()));
    assert_eq!(w.writer.draft(TOPIC, 300), Err(DraftError::Limit));
    assert_eq!(w.gemini.count(), 1);
}

// ---------- BrainWriter: one key store (R3, FQ14) ----------
struct Hanging {
    gets: AtomicUsize,
    held: Mutex<bool>,
    cv: Condvar,
}
impl Hanging {
    fn new() -> Arc<Self> {
        Arc::new(Hanging { gets: AtomicUsize::new(0), held: Mutex::new(true), cv: Condvar::new() })
    }
    fn release(&self) {
        *self.held.lock().unwrap() = false;
        self.cv.notify_all();
    }
}
impl KeyStore for Hanging {
    fn set(&self, _p: ProviderId, _k: &ApiKey) -> Result<(), KeyError> {
        Ok(())
    }
    fn get(&self, _p: ProviderId) -> Result<Option<ApiKey>, KeyError> {
        self.gets.fetch_add(1, Ordering::SeqCst);
        let mut g = self.held.lock().unwrap();
        let t = Instant::now();
        while *g && t.elapsed() < Duration::from_millis(600) {
            g = self.cv.wait_timeout(g, Duration::from_millis(10)).unwrap().0;
        }
        Ok(None)
    }
    fn delete(&self, _p: ProviderId) -> Result<(), KeyError> {
        Ok(())
    }
}

#[test]
fn r3_a_second_draft_while_the_first_key_get_hangs_makes_no_second_inner_get() {
    let inner = Hanging::new();
    let w = W::over(Some(Arc::new(TimedKeys::new(inner.clone(), Duration::from_millis(40)))), Limits { max_in_flight: 2, max_per_hour: 120 });
    assert_eq!(w.writer.draft(TOPIC, 300), Err(DraftError::Keychain), "FQ14: the waiting Keychain");
    assert_eq!(inner.gets.load(Ordering::SeqCst), 1);
    assert_eq!(w.writer.draft(TOPIC, 300), Err(DraftError::Keychain));
    assert_eq!(inner.gets.load(Ordering::SeqCst), 1, "the writer and the brain share one TimedKeys: one read outstanding");
    assert_eq!(w.gemini.count() + w.claude.count(), 0, "no provider call without a key");
    inner.release();
}

#[test]
fn r3_a_plan_while_a_draft_key_get_hangs_makes_no_second_inner_get() {
    let inner = Hanging::new();
    let w = W::over(Some(Arc::new(TimedKeys::new(inner.clone(), Duration::from_millis(40)))), Limits { max_in_flight: 2, max_per_hour: 120 });
    assert_eq!(w.writer.draft(TOPIC, 300), Err(DraftError::Keychain));
    assert_eq!(w.plan_lines(), vec![FQ14.to_string()], "the plan side shows the FQ14 line");
    assert_eq!(inner.gets.load(Ordering::SeqCst), 1);
    inner.release();
}

#[test]
fn r3_a_draft_while_a_plan_key_get_hangs_makes_no_second_inner_get() {
    let inner = Hanging::new();
    let w = W::over(Some(Arc::new(TimedKeys::new(inner.clone(), Duration::from_millis(40)))), Limits { max_in_flight: 2, max_per_hour: 120 });
    assert_eq!(w.plan_lines(), vec![FQ14.to_string()]);
    assert_eq!(w.writer.draft(TOPIC, 300), Err(DraftError::Keychain));
    assert_eq!(inner.gets.load(Ordering::SeqCst), 1);
    inner.release();
}

// ---------- with_retry_until ----------
struct Clk {
    base: Instant,
    off: Cell<Duration>,
}
impl Clk {
    fn new() -> Self {
        Clk { base: Instant::now(), off: Cell::new(Duration::ZERO) }
    }
    fn now(&self) -> Instant {
        self.base + self.off.get()
    }
}
fn rl(s: Option<u64>) -> ProviderError {
    ProviderError::RateLimited { retry_after_s: s }
}
/// Runs `with_retry_until`; the fake sleep moves the fake clock. Returns (result, attempts, sleeps).
fn until(results: Vec<Result<u32, ProviderError>>, policy: &RetryPolicy, budget: Duration, start_at: Duration) -> (Result<u32, ProviderError>, usize, Vec<Duration>) {
    let clk = Clk::new();
    clk.off.set(start_at);
    let sleeps: RefCell<Vec<Duration>> = RefCell::new(vec![]);
    let attempts = Cell::new(0usize);
    let queue = RefCell::new(results.into_iter());
    let sleep = |d: Duration| {
        sleeps.borrow_mut().push(d);
        clk.off.set(clk.off.get() + d);
    };
    let now = || clk.now();
    let deadline = clk.base + budget;
    let out = with_retry_until(policy, &sleep, &now, deadline, || {
        attempts.set(attempts.get() + 1);
        queue.borrow_mut().next().expect("more attempts than scripted results")
    });
    (out, attempts.get(), sleeps.into_inner())
}

#[test]
fn o1_until_success_first_time_makes_one_attempt() {
    assert_eq!(until(vec![Ok(7)], &RETRY, 35 * SEC, Duration::ZERO), (Ok(7), 1, vec![]));
}

#[test]
fn o1_until_a_5xx_with_time_left_retries_once_after_the_backoff() {
    for e in [ProviderError::Server(500), ProviderError::Server(503), ProviderError::Server(529)] {
        assert_eq!(until(vec![Err(e.clone()), Ok(7)], &RETRY, 35 * SEC, Duration::ZERO), (Ok(7), 2, vec![SEC]), "{e:?}");
        assert_eq!(until(vec![Err(e.clone()), Err(e.clone())], &RETRY, 35 * SEC, Duration::ZERO), (Err(e.clone()), 2, vec![SEC]), "{e:?} twice");
    }
}

#[test]
fn o1_until_a_5xx_without_time_left_gives_the_first_error_and_never_sleeps() {
    // 34.5 s used of 35 s: now + 1 s is past the deadline.
    let (r, n, s) = until(vec![Err(ProviderError::Server(503)), Ok(7)], &RETRY, 35 * SEC, Duration::from_millis(34_500));
    assert_eq!((r, n, s), (Err(ProviderError::Server(503)), 1, vec![]));
    // already past the deadline
    let (r, n, s) = until(vec![Err(ProviderError::Server(500)), Ok(7)], &RETRY, 35 * SEC, 36 * SEC);
    assert_eq!((r, n, s), (Err(ProviderError::Server(500)), 1, vec![]));
}

#[test]
fn o1_until_a_wait_that_ends_exactly_at_the_deadline_is_allowed() {
    let (r, n, s) = until(vec![Err(ProviderError::Server(503)), Ok(7)], &RETRY, 35 * SEC, Duration::from_secs(34));
    assert_eq!((r, n, s), (Ok(7), 2, vec![SEC]), "now + wait == deadline");
    let (r, n, s) = until(vec![Err(ProviderError::Server(503)), Ok(7)], &RETRY, 35 * SEC, Duration::from_millis(34_001));
    assert_eq!((r, n, s), (Err(ProviderError::Server(503)), 1, vec![]), "1 ms over");
}

#[test]
fn o1_until_a_429_retry_after_is_checked_against_the_deadline() {
    // Retry-After 3 s (within the 5 s cap): fits a 3 s budget, not a 2 s one.
    assert_eq!(until(vec![Err(rl(Some(3))), Ok(7)], &RETRY, 3 * SEC, Duration::ZERO), (Ok(7), 2, vec![3 * SEC]));
    assert_eq!(until(vec![Err(rl(Some(3))), Ok(7)], &RETRY, 2 * SEC, Duration::ZERO), (Err(rl(Some(3))), 1, vec![]));
    // no Retry-After: the 1 s backoff
    assert_eq!(until(vec![Err(rl(None)), Ok(7)], &RETRY, 35 * SEC, Duration::ZERO), (Ok(7), 2, vec![SEC]));
    assert_eq!(until(vec![Err(rl(None)), Ok(7)], &RETRY, SEC / 2, Duration::ZERO), (Err(rl(None)), 1, vec![]));
}

#[test]
fn o1_until_a_429_with_a_long_retry_after_is_not_retried_even_with_time() {
    assert_eq!(until(vec![Err(rl(Some(6))), Ok(7)], &RETRY, 35 * SEC, Duration::ZERO), (Err(rl(Some(6))), 1, vec![]));
}

#[test]
fn o1_until_other_errors_are_never_retried() {
    for e in [ProviderError::KeyInvalid, ProviderError::Timeout, ProviderError::Offline, ProviderError::BadReply, ProviderError::NotFound, ProviderError::SpendLimit] {
        assert_eq!(until(vec![Err(e.clone()), Ok(7)], &RETRY, 35 * SEC, Duration::ZERO), (Err(e.clone()), 1, vec![]), "{e:?}");
    }
}

#[test]
fn o1_until_respects_max_attempts_and_the_last_error_is_returned() {
    let one = RetryPolicy { max_attempts: 1, backoff: SEC, max_retry_after: 5 * SEC };
    assert_eq!(until(vec![Err(ProviderError::Server(500))], &one, 35 * SEC, Duration::ZERO), (Err(ProviderError::Server(500)), 1, vec![]));
    // time is left, so a retry happens; the second error is final even if it is retryable
    assert_eq!(
        until(vec![Err(ProviderError::Server(500)), Err(ProviderError::KeyInvalid)], &RETRY, 35 * SEC, Duration::ZERO),
        (Err(ProviderError::KeyInvalid), 2, vec![SEC])
    );
}
