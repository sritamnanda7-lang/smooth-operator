// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 7a R1-R3 (FQ14): `TimedKeys` gives up on a Keychain `get` that waits too long (the macOS "Allow access"
//! dialog), keeps one read outstanding, and passes every other call straight through. The wait is injected
//! (tens of milliseconds, not 30 s). The fixed user text for the timeout ("Allow Keychain access in the dialog, then
//! try again") belongs to the draft writer (increment 4) and is not asserted here.
use crate::so::brain::keys::{ApiKey, KeyError, KeyStore, MemoryKeyStore, TimedKeys, KEY_WAIT};
use crate::so::brain::provider::ProviderId;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_millis(40);

/// A store whose `get` hangs until `release` (or 600 ms, so a broken implementation cannot hang the suite).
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
    fn gets(&self) -> usize {
        self.gets.load(Ordering::SeqCst)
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
fn r1_the_key_wait_is_30_seconds() {
    assert_eq!(KEY_WAIT, Duration::from_secs(30));
}

#[test]
fn r1_a_get_that_hangs_gives_up_at_the_wait_with_an_error() {
    let inner = Hanging::new();
    let timed = TimedKeys::new(inner.clone(), WAIT);
    let t = Instant::now();
    let r = timed.get(ProviderId::Claude);
    let took = t.elapsed();
    inner.release();
    assert!(r.is_err(), "a get that waited too long is an error, never Ok(None): {:?}", r.map(|k| k.is_some()));
    assert!(took >= WAIT, "not before the wait: {took:?}");
    assert!(took < Duration::from_millis(300), "and not much after it: {took:?}");
    assert_eq!(inner.gets(), 1);
}

#[test]
fn r2_the_normal_path_is_unchanged() {
    let mem = Arc::new(MemoryKeyStore::new());
    let timed = TimedKeys::new(mem.clone(), Duration::from_secs(5));
    let key = "k".repeat(30);
    timed.set(ProviderId::Claude, &ApiKey::parse(&key).unwrap()).unwrap();
    let got = timed.get(ProviderId::Claude).unwrap().expect("the saved key");
    assert_eq!(got.expose(), key);
    assert!(timed.get(ProviderId::Gemini).unwrap().is_none(), "no key for the other provider");
    timed.delete(ProviderId::Claude).unwrap();
    assert!(timed.get(ProviderId::Claude).unwrap().is_none());
    // the inner store sees the same calls
    assert!(mem.get(ProviderId::Claude).unwrap().is_none());
}

#[test]
fn r2_inner_errors_pass_through_unchanged() {
    struct Failing(KeyError);
    impl KeyStore for Failing {
        fn set(&self, _p: ProviderId, _k: &ApiKey) -> Result<(), KeyError> {
            Err(self.0)
        }
        fn get(&self, _p: ProviderId) -> Result<Option<ApiKey>, KeyError> {
            Err(self.0)
        }
        fn delete(&self, _p: ProviderId) -> Result<(), KeyError> {
            Err(self.0)
        }
    }
    for e in [KeyError::Locked, KeyError::Denied, KeyError::Backend] {
        let timed = TimedKeys::new(Arc::new(Failing(e)), Duration::from_secs(5));
        assert_eq!(timed.get(ProviderId::Claude).err(), Some(e));
        assert_eq!(timed.delete(ProviderId::Claude).err(), Some(e));
        assert_eq!(timed.set(ProviderId::Claude, &ApiKey::parse(&"k".repeat(30)).unwrap()).err(), Some(e));
    }
}

#[test]
fn r3_a_second_get_while_the_first_hangs_makes_no_second_inner_get() {
    let inner = Hanging::new();
    let timed = Arc::new(TimedKeys::new(inner.clone(), WAIT));
    assert!(timed.get(ProviderId::Claude).is_err(), "the first one timed out; the inner read is still outstanding");
    assert_eq!(inner.gets(), 1);
    let t2 = timed.clone();
    let second = std::thread::spawn(move || t2.get(ProviderId::Claude));
    let r = second.join().expect("the second call returns");
    assert!(r.is_err(), "it waits on the outstanding read and times out too");
    assert_eq!(inner.gets(), 1, "at most one Keychain read outstanding");
    inner.release();
}

// ---------- FQ14: the brain maps a waiting Keychain to outcome 16 and the fixed text ----------
use super::brain_support::{brain_records, leaks, outcomes, FailStore, Scripted, PLAN_OK};
use super::rules_support::{captured, in_child, install_capture, run_isolated, FakeClock};
use crate::so::brain::brain::{Brain, BrainChoice, Limits};
use crate::so::brain::provider::Provider;
use crate::so::panel::Kind;
use crate::so::rules::SlowRouter;

const FQ14: &str = "Allow Keychain access in the dialog, then try again";
const SAY_TEXT: &str = "play blinding lights on youtube";

fn brain_over(store: Arc<dyn KeyStore>, p: Arc<Scripted>) -> (Brain, Arc<FakeClock>) {
    let clock = FakeClock::new();
    let brain = Brain::new(
        vec![p as Arc<dyn Provider>],
        store,
        Arc::new(|| BrainChoice { provider: ProviderId::Gemini, model: "gemini-3.5-flash-lite".into() }),
        clock.clone(),
        Arc::new(|_| {}),
        Limits { max_in_flight: 2, max_per_hour: 120 },
    );
    (brain, clock)
}

#[test]
fn fq14_a_waiting_keychain_gives_the_fixed_line_and_no_provider_call() {
    let p = Scripted::new(ProviderId::Gemini, Ok(PLAN_OK.to_string()));
    let (brain, clock) = brain_over(Arc::new(FailStore(KeyError::Waiting)), p.clone());
    let r = brain.think(SAY_TEXT, clock.at(0));
    let lines: Vec<(String, Kind)> = r.lines.iter().map(|l| (l.text.clone(), l.kind)).collect();
    assert_eq!(lines, vec![(FQ14.to_string(), Kind::Warn)]);
    assert_eq!(p.count(), 0, "no request without a key");
}

#[test]
fn fq14_the_waiting_keychain_is_outcome_16_in_the_log_with_integers_only() {
    run_isolated(module_path!(), "fq14_inner");
}
#[test]
#[ignore]
fn fq14_inner() {
    if !in_child() {
        return;
    }
    install_capture();
    let baseline = captured().len();
    let p = Scripted::new(ProviderId::Gemini, Ok(PLAN_OK.to_string()));
    let (brain, clock) = brain_over(Arc::new(FailStore(KeyError::Waiting)), p);
    let _ = brain.think(SAY_TEXT, clock.at(0));
    let recs = brain_records(&captured().into_iter().skip(baseline).collect::<Vec<_>>());
    assert_eq!(outcomes(&recs), vec![16], "{recs:?}");
    assert_eq!(leaks(&recs), Vec::<String>::new());
}

#[test]
fn fq14_a_real_timed_keys_over_a_hanging_store_reaches_the_brain_as_the_fq14_line() {
    let inner = Hanging::new();
    let timed: Arc<dyn KeyStore> = Arc::new(TimedKeys::new(inner.clone(), WAIT));
    let p = Scripted::new(ProviderId::Gemini, Ok(PLAN_OK.to_string()));
    let (brain, clock) = brain_over(timed, p.clone());
    let r = brain.think(SAY_TEXT, clock.at(0));
    inner.release();
    assert_eq!(r.lines.iter().map(|l| l.text.clone()).collect::<Vec<_>>(), vec![FQ14.to_string()]);
    assert_eq!(p.count(), 0);
    assert_eq!(inner.gets(), 1);
}
