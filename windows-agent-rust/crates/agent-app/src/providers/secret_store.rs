//! Secret storage. Keys and tokens are never written to plain files and
//! never logged (only the secret *name* and error kind are logged).
//!
//! Windows: `keyring` crate -> Windows Credential Manager (DPAPI-backed,
//! current user). NOTE: keyring 3 has NO default credential store — the
//! `windows-native` feature must be enabled in Cargo.toml, otherwise the
//! crate silently uses its mock store: `set_password` returns Ok but
//! nothing is persisted and every later `get_password` is NoEntry. That
//! was the "Gemini works but Live voice says no key" bug (2026-12-20).
//! Other platforms (VM development): in-memory only, so keys last for
//! this run only and the UI says so honestly.
//!
//! Whatever the backing store, `default_store` wraps it in
//! [`CachedStore`]: a value saved successfully in this run is always
//! readable again in this run, and `set` verifies by reading back from
//! the backing store before reporting success.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub const SERVICE: &str = "RemotePcAgent";

// Windows Credential Manager limits each individual value. Keep the
// complete ChatGPT record in the same protected store, publishing a short
// index only after all pieces have been written and read back.
#[cfg(any(windows, test))]
struct RecordStore<S>(S, Mutex<()>);

#[cfg(any(windows, test))]
fn parts(index: &str) -> Option<Vec<String>> {
    let (generation, count) = index.strip_prefix("saydesk-v1:")?.split_once(':')?;
    let count: usize = count.parse().ok()?;
    if !(1..=128).contains(&count) || generation.len() != 16 ||
        !generation.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
    Some((0..count).map(|i| format!("{KEY_CHATGPT_RECORD}.{generation}.{i}")).collect())
}

#[cfg(any(windows, test))]
impl<S: SecretStore> SecretStore for RecordStore<S> {
    fn get(&self, name: &str) -> Option<String> {
        if name != KEY_CHATGPT_RECORD { return self.0.get(name); }
        let _lock = self.1.lock().unwrap();
        let raw = self.0.get(name)?;
        if !raw.starts_with("saydesk-v1:") { return Some(raw); }
        parts(&raw)?.iter().map(|k| self.0.get(k)).collect::<Option<String>>()
    }
    fn set(&self, name: &str, value: &str) -> Result<(), String> {
        if name != KEY_CHATGPT_RECORD { return self.0.set(name, value); }
        let _lock = self.1.lock().unwrap();
        let previous = self.0.get(name).and_then(|s| parts(&s)).unwrap_or_default();
        let mut bytes = [0u8; 8];
        getrandom::fill(&mut bytes).map_err(|_| "Could not prepare protected storage.")?;
        let mut chunks = Vec::new();
        let mut rest = value;
        while !rest.is_empty() {
            let mut n = rest.len().min(1024);
            while !rest.is_char_boundary(n) { n -= 1; }
            chunks.push(&rest[..n]);
            rest = &rest[n..];
        }
        let index = format!("saydesk-v1:{:016x}:{}", u64::from_le_bytes(bytes), chunks.len());
        let keys = parts(&index).ok_or("The account record is too large.")?;
        let result = (|| {
            for (key, chunk) in keys.iter().zip(chunks) {
                self.0.set(key, chunk)?;
                if self.0.get(key).as_deref() != Some(chunk) {
                    return Err("Windows could not verify the saved sign-in.".to_string());
                }
            }
            self.0.set(name, &index)?;
            if self.0.get(name).as_deref() != Some(index.as_str()) {
                return Err("Windows could not verify the saved account index.".to_string());
            }
            Ok(())
        })();
        for key in if result.is_ok() { previous } else { keys } {
            let _ = self.0.delete(&key);
        }
        result
    }
    fn delete(&self, name: &str) -> Result<(), String> {
        if name != KEY_CHATGPT_RECORD { return self.0.delete(name); }
        let _lock = self.1.lock().unwrap();
        let keys = self.0.get(name).and_then(|s| parts(&s)).unwrap_or_default();
        for key in keys { self.0.delete(&key)?; }
        self.0.delete(name)
    }
    fn describe(&self) -> &'static str { self.0.describe() }
}

#[test]
fn account_record_roundtrip() {
    let s = RecordStore(MemoryStore::default(), Mutex::new(()));
    s.0.set(KEY_CHATGPT_RECORD, "old").unwrap();
    assert_eq!(s.get(KEY_CHATGPT_RECORD).unwrap(), "old");
    let value = "account বাংলা".repeat(800);
    s.set(KEY_CHATGPT_RECORD, &value).unwrap();
    assert_eq!(s.get(KEY_CHATGPT_RECORD).unwrap(), value);
    let old = parts(&s.0.get(KEY_CHATGPT_RECORD).unwrap()).unwrap();
    s.set(KEY_CHATGPT_RECORD, "updated").unwrap();
    assert!(old.iter().all(|k| s.0.get(k).is_none()));
    s.delete(KEY_CHATGPT_RECORD).unwrap();
    assert!(s.get(KEY_CHATGPT_RECORD).is_none());
}

pub const KEY_GEMINI: &str = "gemini_api_key";
pub const KEY_CLAUDE: &str = "claude_api_key";
pub const KEY_OPENAI: &str = "openai_api_key";
/// Generic OpenAI-compatible provider key (OpenRouter/DeepSeek/own
/// server/...). Base URL + model are non-secret and live in
/// `custom-provider.json` (see providers::openai_compat).
pub const KEY_CUSTOM_API: &str = "custom_provider_api_key";
pub const KEY_CHATGPT_RECORD: &str = "chatgpt_sign_in_record";
pub const KEY_CHATGPT_HOST_ID: &str = "chatgpt_host_id";

pub trait SecretStore: Send + Sync {
    fn get(&self, name: &str) -> Option<String>;
    fn set(&self, name: &str, value: &str) -> Result<(), String>;
    fn delete(&self, name: &str) -> Result<(), String>;
    /// Short honest line for the UI about where secrets live.
    fn describe(&self) -> &'static str;
}

pub fn default_store() -> Arc<dyn SecretStore> {
    #[cfg(windows)]
    let inner: Arc<dyn SecretStore> = Arc::new(RecordStore(WindowsKeyringStore, Mutex::new(())));
    #[cfg(not(windows))]
    let inner: Arc<dyn SecretStore> = Arc::new(MemoryStore::default());
    Arc::new(CachedStore::new(inner))
}

/// In-memory cache over a backing store.
///
/// - `set` writes to the backing store, reads it back, and only then
///   caches + reports success. A read-back mismatch is a visible error,
///   never a silent "saved".
/// - `get` serves the cache first, so a key saved this run is found by
///   every screen (Connect AI, Live voice, planner) in the same run
///   even if the backing store misbehaves.
/// - `delete` clears both layers.
pub struct CachedStore {
    inner: Arc<dyn SecretStore>,
    cache: Mutex<HashMap<String, String>>,
}

impl CachedStore {
    pub fn new(inner: Arc<dyn SecretStore>) -> Self {
        Self {
            inner,
            cache: Mutex::new(HashMap::new()),
        }
    }
}

impl SecretStore for CachedStore {
    fn get(&self, name: &str) -> Option<String> {
        if let Some(v) = self.cache.lock().unwrap().get(name) {
            return Some(v.clone());
        }
        let v = self.inner.get(name)?;
        self.cache
            .lock()
            .unwrap()
            .insert(name.to_string(), v.clone());
        Some(v)
    }

    fn set(&self, name: &str, value: &str) -> Result<(), String> {
        self.inner.set(name, value)?;
        match self.inner.get(name) {
            Some(back) if back == value => {
                self.cache
                    .lock()
                    .unwrap()
                    .insert(name.to_string(), value.to_string());
                Ok(())
            }
            other => {
                eprintln!(
                    "secret_store: read-back after saving '{name}' {}",
                    if other.is_some() {
                        "returned a different value"
                    } else {
                        "found nothing (backing store did not persist it)"
                    }
                );
                Err(
                    "The key worked, but Windows did not keep it saved. \
                     Please press Save and check again."
                        .to_string(),
                )
            }
        }
    }

    fn delete(&self, name: &str) -> Result<(), String> {
        self.cache.lock().unwrap().remove(name);
        self.inner.delete(name)
    }

    fn describe(&self) -> &'static str {
        self.inner.describe()
    }
}

#[cfg(windows)]
pub struct WindowsKeyringStore;

#[cfg(windows)]
impl SecretStore for WindowsKeyringStore {
    fn get(&self, name: &str) -> Option<String> {
        let entry = match keyring::Entry::new(SERVICE, name) {
            Ok(e) => e,
            Err(e) => {
                eprintln!("secret_store: cannot open entry '{name}': {e}");
                return None;
            }
        };
        match entry.get_password() {
            Ok(v) if !v.is_empty() => Some(v),
            Ok(_) => {
                eprintln!("secret_store: '{name}' is saved but empty");
                None
            }
            Err(keyring::Error::NoEntry) => {
                eprintln!("secret_store: '{name}' not found in Credential Manager");
                None
            }
            Err(e) => {
                eprintln!("secret_store: reading '{name}' failed: {e}");
                None
            }
        }
    }
    fn set(&self, name: &str, value: &str) -> Result<(), String> {
        keyring::Entry::new(SERVICE, name)
            .and_then(|e| e.set_password(value))
            .map_err(|e| {
                eprintln!("secret_store: saving '{name}' failed: {e}");
                "Windows could not save it safely. Please try again.".to_string()
            })
    }
    fn delete(&self, name: &str) -> Result<(), String> {
        match keyring::Entry::new(SERVICE, name) {
            Ok(e) => match e.delete_credential() {
                Ok(()) => Ok(()),
                Err(keyring::Error::NoEntry) => Ok(()),
                Err(e) => {
                    eprintln!("secret_store: deleting '{name}' failed: {e}");
                    Err("Windows could not remove it. Please try again.".into())
                }
            },
            Err(e) => {
                eprintln!("secret_store: cannot open entry '{name}': {e}");
                Err("Windows could not open the safe store.".into())
            }
        }
    }
    fn describe(&self) -> &'static str {
        "Saved safely in Windows Credential Manager on this PC only."
    }
}

/// Keys for one test run.
#[cfg(test)]
#[derive(Default)]
pub struct MemoryStore {
    map: Mutex<HashMap<String, String>>,
}

#[cfg(test)]
impl SecretStore for MemoryStore {
    fn get(&self, name: &str) -> Option<String> {
        self.map.lock().unwrap().get(name).cloned()
    }
    fn set(&self, name: &str, value: &str) -> Result<(), String> {
        self.map
            .lock()
            .unwrap()
            .insert(name.to_string(), value.to_string());
        Ok(())
    }
    fn delete(&self, name: &str) -> Result<(), String> {
        self.map.lock().unwrap().remove(name);
        Ok(())
    }
    fn describe(&self) -> &'static str {
        "This test build keeps keys for this run only. On Windows they are saved safely."
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mimics the keyring mock store: set reports Ok, nothing persists.
    struct AmnesiacStore;
    impl SecretStore for AmnesiacStore {
        fn get(&self, _name: &str) -> Option<String> {
            None
        }
        fn set(&self, _name: &str, _value: &str) -> Result<(), String> {
            Ok(())
        }
        fn delete(&self, _name: &str) -> Result<(), String> {
            Ok(())
        }
        fn describe(&self) -> &'static str {
            "amnesiac"
        }
    }

    #[test]
    fn saved_key_is_found_again_in_same_run() {
        let store = CachedStore::new(Arc::new(MemoryStore::default()));
        store.set(KEY_GEMINI, "test-key").unwrap();
        assert_eq!(store.get(KEY_GEMINI).as_deref(), Some("test-key"));
    }

    #[test]
    fn non_persisting_backing_store_is_a_visible_error() {
        // The 2026-12-20 bug: set Ok + get None must never look saved.
        let store = CachedStore::new(Arc::new(AmnesiacStore));
        assert!(store.set(KEY_GEMINI, "test-key").is_err());
        assert_eq!(store.get(KEY_GEMINI), None);
    }

    #[test]
    fn delete_clears_cache_and_backing() {
        let store = CachedStore::new(Arc::new(MemoryStore::default()));
        store.set(KEY_GEMINI, "test-key").unwrap();
        store.delete(KEY_GEMINI).unwrap();
        assert_eq!(store.get(KEY_GEMINI), None);
    }

    #[test]
    fn get_populates_cache_from_backing() {
        let inner = Arc::new(MemoryStore::default());
        inner.set(KEY_GEMINI, "from-disk").unwrap();
        let store = CachedStore::new(inner);
        assert_eq!(store.get(KEY_GEMINI).as_deref(), Some("from-disk"));
        assert_eq!(store.get(KEY_GEMINI).as_deref(), Some("from-disk"));
    }
}
