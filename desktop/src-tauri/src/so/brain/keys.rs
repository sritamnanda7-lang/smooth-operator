// SPDX-License-Identifier: FSL-1.1-MIT
//! API keys. `ApiKey` refuses to print, copy or serialise its secret. Keys live only in the macOS
//! Keychain (via `keyring`, added in increment 3).

use super::provider::ProviderId;
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// A wrapper type: no `Clone`, `Display`, `Serialize` or `specta::Type`; `Debug` prints "ApiKey(<redacted>)".
pub struct ApiKey(String);

/// Hand-written (not derived) so the secret can never appear in a debug print or a panic message.
impl std::fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ApiKey(<redacted>)")
    }
}

impl ApiKey {
    /// Trims, then checks: visible ASCII only (no spaces), 20-256 characters. No provider prefix check
    /// (key formats change).
    pub fn parse(raw: &str) -> Result<ApiKey, KeyFormatError> {
        let text = raw.trim();
        if text.is_empty() {
            return Err(KeyFormatError::Empty);
        }
        if !text.bytes().all(|b| (0x21..=0x7e).contains(&b)) {
            return Err(KeyFormatError::BadChars);
        }
        match text.len() {
            0..=19 => Err(KeyFormatError::TooShort),
            20..=256 => Ok(ApiKey(text.to_string())),
            _ => Err(KeyFormatError::TooLong),
        }
    }

    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyFormatError {
    Empty,
    TooShort,
    TooLong,
    BadChars,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyError {
    Locked,
    Denied,
    Backend,
    /// A Keychain read is still waiting (the macOS "Allow access" dialog): `TimedKeys` gave up on it.
    Waiting,
}

pub trait KeyStore: Send + Sync {
    fn set(&self, p: ProviderId, key: &ApiKey) -> Result<(), KeyError>;
    fn get(&self, p: ProviderId) -> Result<Option<ApiKey>, KeyError>;
    /// A missing key is `Ok`.
    fn delete(&self, p: ProviderId) -> Result<(), KeyError>;
}

pub const SERVICE_RELEASE: &str = "com.sritamnanda.smoothoperator.brain";
pub const SERVICE_DEBUG: &str = "com.sritamnanda.smoothoperator.brain.dev";

/// Debug builds use their own Keychain service so dev and shipped keys never mix.
pub fn service() -> &'static str {
    if cfg!(debug_assertions) {
        SERVICE_DEBUG
    } else {
        SERVICE_RELEASE
    }
}

/// The account name of a provider inside a Keychain service: "claude" or "gemini".
fn account(p: ProviderId) -> &'static str {
    match p {
        ProviderId::Claude => "claude",
        ProviderId::Gemini => "gemini",
    }
}

/// Crate-private Keychain helpers shared by `KeyringStore` and `link/token.rs` (step 5). Other systems
/// fail closed with `KeyError::Backend`. All calls block.
#[cfg(target_os = "macos")]
pub(crate) fn keychain_set(service: &str, account: &str, secret: &str) -> Result<(), KeyError> {
    let entry = keyring::Entry::new(service, account).map_err(|e| map_keyring(&e))?;
    entry.set_password(secret).map_err(|e| map_keyring(&e))
}

/// A missing item is `Ok(None)`.
#[cfg(target_os = "macos")]
pub(crate) fn keychain_get(service: &str, account: &str) -> Result<Option<String>, KeyError> {
    let entry = keyring::Entry::new(service, account).map_err(|e| map_keyring(&e))?;
    match entry.get_password() {
        Ok(text) => Ok(Some(text)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(map_keyring(&e)),
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn keychain_set(_service: &str, _account: &str, _secret: &str) -> Result<(), KeyError> {
    Err(KeyError::Backend)
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn keychain_get(_service: &str, _account: &str) -> Result<Option<String>, KeyError> {
    Err(KeyError::Backend)
}

/// The real macOS Keychain (the Mac's password safe), through the `keyring` crate. All calls block, so
/// callers use `spawn_blocking`. One internal lock makes calls on one store run one at a time.
pub struct KeyringStore {
    service: String,
    lock: Mutex<()>,
}

impl KeyringStore {
    pub fn new(service: &str) -> Self {
        KeyringStore { service: service.to_string(), lock: Mutex::new(()) }
    }
}

/// Maps a Keychain failure to a fixed code. The crate's error text is dropped: it could name the item.
#[cfg(target_os = "macos")]
use keyring::Error as Kc;

#[cfg(target_os = "macos")]
fn map_keyring(e: &Kc) -> KeyError {
    match e {
        Kc::NoStorageAccess(_) => KeyError::Locked,
        Kc::PlatformFailure(_) => KeyError::Denied,
        _ => KeyError::Backend,
    }
}

#[cfg(target_os = "macos")]
impl KeyStore for KeyringStore {
    fn set(&self, p: ProviderId, secret: &ApiKey) -> Result<(), KeyError> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        keychain_set(&self.service, account(p), secret.expose())
    }
    fn get(&self, p: ProviderId) -> Result<Option<ApiKey>, KeyError> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        Ok(keychain_get(&self.service, account(p))?.and_then(|text| ApiKey::parse(&text).ok()))
    }
    fn delete(&self, p: ProviderId) -> Result<(), KeyError> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let entry = keyring::Entry::new(&self.service, account(p)).map_err(|e| map_keyring(&e))?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(map_keyring(&e)),
        }
    }
}

/// Other systems have no store yet (Windows comes in its own phase): every call fails closed.
#[cfg(not(target_os = "macos"))]
impl KeyStore for KeyringStore {
    fn set(&self, _p: ProviderId, _secret: &ApiKey) -> Result<(), KeyError> {
        let _ = (&self.service, &self.lock, account(_p));
        Err(KeyError::Backend)
    }
    fn get(&self, _p: ProviderId) -> Result<Option<ApiKey>, KeyError> {
        Err(KeyError::Backend)
    }
    fn delete(&self, _p: ProviderId) -> Result<(), KeyError> {
        Err(KeyError::Backend)
    }
}

/// How long a Keychain read may wait (the macOS "Allow access" dialog) before the user is told.
pub const KEY_WAIT: Duration = Duration::from_secs(30);

/// "Is a read running?" flag plus a bell to wake whoever waits for it to end.
type Busy = Arc<(Mutex<bool>, Condvar)>;

/// Clears the busy flag when the read ends, also if it panics.
struct Done(Busy);

impl Drop for Done {
    fn drop(&mut self) {
        *self.0 .0.lock().unwrap_or_else(|e| e.into_inner()) = false;
        self.0 .1.notify_all();
    }
}

/// Wraps a store so `get` gives up after the wait with `KeyError::Waiting`. At most one Keychain read is
/// outstanding: a read that outlived its wait keeps running on its own short thread, and a 2nd `get` waits for it
/// (within its own wait) instead of starting another. `set` and `delete` pass straight through.
pub struct TimedKeys {
    inner: Arc<dyn KeyStore>,
    wait: Duration,
    busy: Busy,
}

impl TimedKeys {
    pub fn new(inner: Arc<dyn KeyStore>, wait: Duration) -> Self {
        TimedKeys { inner, wait, busy: Arc::new((Mutex::new(false), Condvar::new())) }
    }
}

impl KeyStore for TimedKeys {
    fn set(&self, p: ProviderId, key: &ApiKey) -> Result<(), KeyError> {
        self.inner.set(p, key)
    }
    fn get(&self, p: ProviderId) -> Result<Option<ApiKey>, KeyError> {
        let deadline = Instant::now() + self.wait;
        // 1. Take the one read slot, waiting for an older read if there is one.
        {
            let (lock, bell) = &*self.busy;
            let mut busy = lock.lock().unwrap_or_else(|e| e.into_inner());
            while *busy {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(KeyError::Waiting);
                }
                busy = bell.wait_timeout(busy, left).unwrap_or_else(|e| e.into_inner()).0;
            }
            *busy = true;
        }
        // 2. Read on a helper thread so this call can stop waiting; the thread frees the slot when it ends.
        let (tx, rx) = std::sync::mpsc::channel();
        let (inner, done) = (self.inner.clone(), Done(self.busy.clone()));
        let spawned = std::thread::Builder::new().name("so-keyget".into()).spawn(move || {
            let _done = done;
            let _ = tx.send(inner.get(p)); // nobody listening any more = the result is dropped
        });
        if spawned.is_err() {
            // The closure (and its `Done`) was dropped: the slot is free again.
            return Err(KeyError::Backend);
        }
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(r) => r,
            Err(_) => Err(KeyError::Waiting),
        }
    }
    fn delete(&self, p: ProviderId) -> Result<(), KeyError> {
        self.inner.delete(p)
    }
}

/// In memory only: tests and the debug fake mode. Keys are lost when the app quits.
pub struct MemoryKeyStore {
    items: Mutex<HashMap<&'static str, String>>,
}

impl MemoryKeyStore {
    pub fn new() -> Self {
        MemoryKeyStore { items: Mutex::new(HashMap::new()) }
    }
}

impl Default for MemoryKeyStore {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyStore for MemoryKeyStore {
    fn set(&self, p: ProviderId, secret: &ApiKey) -> Result<(), KeyError> {
        let mut items = self.items.lock().unwrap_or_else(|e| e.into_inner());
        items.insert(account(p), secret.expose().to_string());
        Ok(())
    }
    fn get(&self, p: ProviderId) -> Result<Option<ApiKey>, KeyError> {
        let items = self.items.lock().unwrap_or_else(|e| e.into_inner());
        Ok(items.get(account(p)).and_then(|t| ApiKey::parse(t).ok()))
    }
    fn delete(&self, p: ProviderId) -> Result<(), KeyError> {
        let mut items = self.items.lock().unwrap_or_else(|e| e.into_inner());
        items.remove(account(p));
        Ok(())
    }
}
