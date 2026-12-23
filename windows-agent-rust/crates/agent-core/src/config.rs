//! Persisted config, compatible with v1 `%APPDATA%\RemotePcAgent\config.json`
//! (same keys; unknown keys preserved on save; broken config never blocks
//! startup). Provider API keys are stored DPAPI-encrypted on Windows and
//! never logged or shown back.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// How much SayDesk may do before asking the user first
/// (Opensky-style "ask before" levels). Enforced by the dispatcher
/// gate; the brain loop's own risky-click confirmation is separate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum AutonomyLevel {
    /// Default: ask only before gated/risky catalog commands
    /// (lock, sleep, restart, shutdown, emptying bins/temp,
    /// zip, rename) — the pre-existing behavior.
    #[default]
    AskRiskyOnly,
    /// Ask before every action command (read-only ping/help/list
    /// commands and stop never ask).
    AskEveryAction,
    /// Never ask except before destructive commands (emptying the
    /// Recycle Bin/temp files, restart, shutdown, lock, sleep,
    /// undoing a file action). Zip/rename run without asking;
    /// both are undoable via `undo_last`.
    AskNeverExceptDestructive,
}

impl AutonomyLevel {
    pub fn as_str(&self) -> &'static str {
        match self {
            AutonomyLevel::AskRiskyOnly => "ask-risky-only",
            AutonomyLevel::AskEveryAction => "ask-every-action",
            AutonomyLevel::AskNeverExceptDestructive => "ask-never-except-destructive",
        }
    }
    pub fn from_str_loose(s: &str) -> Option<Self> {
        Some(match s.trim().to_lowercase().as_str() {
            "ask-risky-only" | "risky" | "default" => AutonomyLevel::AskRiskyOnly,
            "ask-every-action" | "every" | "always" => AutonomyLevel::AskEveryAction,
            "ask-never-except-destructive" | "never" | "destructive" => {
                AutonomyLevel::AskNeverExceptDestructive
            }
            _ => return None,
        })
    }
}

/// Per-day usage counters (cost/limit visibility: "how many commands
/// and live sessions today"). `date` is the local `YYYY-MM-DD` the
/// counts belong to; a stale date reads as zero for today.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct UsageCounters {
    pub date: String,
    pub commands_today: u64,
    pub live_sessions_today: u64,
}

impl UsageCounters {
    pub fn today() -> String {
        chrono::Local::now().format("%Y-%m-%d").to_string()
    }
    /// Counters as they stand for today (zeroed when `date` is stale).
    pub fn for_today(&self) -> UsageCounters {
        if self.date == Self::today() {
            self.clone()
        } else {
            UsageCounters { date: Self::today(), commands_today: 0, live_sessions_today: 0 }
        }
    }
    fn roll_to_today(&mut self) {
        *self = self.for_today();
    }
    pub fn record_command(&mut self) {
        self.roll_to_today();
        self.commands_today += 1;
    }
    pub fn record_live_session(&mut self) {
        self.roll_to_today();
        self.live_sessions_today += 1;
    }
}

/// Cap for stored custom instructions (prompt size guard).
pub const MAX_CUSTOM_INSTRUCTIONS_CHARS: usize = 4000;

fn deserialize_autonomy_level<'de, D>(deserializer: D) -> Result<AutonomyLevel, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<String>::deserialize(deserializer)?;
    Ok(value
        .as_deref()
        .and_then(AutonomyLevel::from_str_loose)
        .unwrap_or_default())
}

pub const DEFAULT_PORT: u16 = 8765;
/// Empty in the public build: everybody uses a relay of their own.
/// To build for yourself with your address already filled in, set
/// SAYDESK_DEFAULT_RELAY before `cargo build`.
pub const DEFAULT_RELAY_URL: &str = match option_env!("SAYDESK_DEFAULT_RELAY") {
    Some(url) => url,
    None => "",
};
const PAIRING_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AgentConfig {
    pub pairing_code: String,
    /// v1 key kept for compatibility. v2 UI is English only; anything
    /// other than "en" in an old file is preserved but ignored by the GUI.
    pub language: String,
    pub port: u16,
    pub relay_url: String,
    pub mask_sensitive: bool,
    /// Window titles / app names that are never captured
    /// (Settings list). Matching frames are blanked like
    /// sensitive screens, even when `mask_sensitive` is off.
    pub exclude_capture_apps: Vec<String>,
    pub wake_poll_enabled: bool,
    pub wake_poll_interval_minutes: u32,
    pub wake_poll_resleep: bool,
    /// Private mode: cloud providers are blocked; only built-in
    /// catalog commands (and, once the brain exposes a local-only
    /// flag, saved recipes / a local model) may run. Default off.
    pub private_mode: bool,
    /// Ask-before level for the dispatcher permission gate.
    /// An unknown value in the file falls back to the default
    /// instead of breaking the whole config load.
    #[serde(default, deserialize_with = "deserialize_autonomy_level")]
    pub autonomy_level: AutonomyLevel,
    /// Standing user rules for the brain prompt, e.g. "always open
    /// email in the browser". Stored verbatim (trimmed, capped);
    /// read it through [`AgentConfig::custom_instructions_for_prompt`].
    pub custom_instructions: String,
    /// Commands / live sessions counted for today.
    pub usage: UsageCounters,
    /// Unknown keys from an existing config.json, preserved on save.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            pairing_code: String::new(),
            language: "en".to_string(),
            port: DEFAULT_PORT,
            relay_url: String::new(),
            mask_sensitive: true,
            exclude_capture_apps: Vec::new(),
            wake_poll_enabled: false,
            wake_poll_interval_minutes: 5,
            wake_poll_resleep: true,
            private_mode: false,
            autonomy_level: AutonomyLevel::default(),
            custom_instructions: String::new(),
            usage: UsageCounters::default(),
            extra: Map::new(),
        }
    }
}

impl AgentConfig {
    /// Load from `path`; missing/broken file yields defaults (v1 behavior).
    /// A pairing code is generated if missing/blank. An older short saved
    /// code is NOT silently replaced (it is the relay room identity).
    pub fn load(path: &Path) -> Self {
        let mut cfg: AgentConfig = std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        // A readable code wins: it comes from an older version or was
        // typed in by hand. The next save encrypts it.
        let sealed = cfg.extra.remove(SEALED_CODE);
        if cfg.pairing_code.trim().is_empty() {
            if let Some(code) = sealed.as_ref().and_then(Value::as_str).and_then(open_code) {
                cfg.pairing_code = code;
            }
        }
        cfg.repair();
        cfg
    }

    pub fn repair(&mut self) {
        if self.pairing_code.trim().is_empty() {
            self.pairing_code = generate_pairing_code();
        } else {
            self.pairing_code = self.pairing_code.trim().to_string();
        }
        if self.port == 0 {
            self.port = DEFAULT_PORT;
        }
        self.relay_url = self.relay_url.trim().to_string();
        self.wake_poll_interval_minutes = self.wake_poll_interval_minutes.clamp(5, 15);
        if self.language.is_empty() {
            self.language = "en".to_string();
        }
        self.custom_instructions = self
            .custom_instructions
            .trim()
            .chars()
            .take(MAX_CUSTOM_INSTRUCTIONS_CHARS)
            .collect();
        self.usage = self.usage.for_today();
        self.exclude_capture_apps =
            crate::masking::clean_exclude_apps(self.exclude_capture_apps.clone());
    }

    /// True when cloud providers may be used (private mode off).
    pub fn cloud_providers_allowed(&self) -> bool {
        !self.private_mode
    }

    /// The user's standing rules, ready to append to a brain system
    /// prompt. `None` when nothing is stored, so callers can skip
    /// the section entirely instead of sending an empty heading.
    /// The brain must still treat these as user preferences, never
    /// as permission to skip safety gates.
    pub fn custom_instructions_for_prompt(&self) -> Option<String> {
        let text = self.custom_instructions.trim();
        if text.is_empty() {
            None
        } else {
            Some(format!(
                "USER'S STANDING INSTRUCTIONS (follow these preferences unless they \
                 conflict with safety rules or the current request):\n{text}"
            ))
        }
    }

    /// Today's counters (zeroed when the stored date is stale).
    pub fn usage_today(&self) -> UsageCounters {
        self.usage.for_today()
    }

    pub fn record_command_today(&mut self) {
        self.usage.record_command();
    }

    pub fn record_live_session_today(&mut self) {
        self.usage.record_live_session();
    }

    /// Merge into the existing JSON file, preserving unknown keys.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let mut obj: Map<String, Value> = std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        let mine = serde_json::to_value(self).unwrap_or(Value::Null);
        if let Value::Object(mine) = mine {
            for (k, v) in mine {
                obj.insert(k, v);
            }
        }
        obj.remove(SEALED_CODE);
        if let Some(sealed) = seal_code(&self.pairing_code) {
            obj.insert(SEALED_CODE.into(), sealed.into());
            obj.insert("pairingCode".into(), "".into());
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(&Value::Object(obj))?)?;
        std::fs::rename(&tmp, path)
    }

    pub fn relay_enabled(&self) -> bool {
        !self.relay_url.trim().is_empty()
    }

    /// Display form grouped in fours; stored/QR value stays ungrouped.
    pub fn pairing_code_grouped(&self) -> String {
        group_code(&self.pairing_code)
    }

    pub fn short_code_warning(&self) -> bool {
        self.relay_enabled() && self.pairing_code.chars().count() < 20
    }
}

/// The pairing code as it lies on disk: encrypted for this Windows
/// user. Whoever copies config.json cannot connect with it.
const SEALED_CODE: &str = "pairingCodeProtected";

#[cfg(windows)]
fn seal_code(code: &str) -> Option<String> {
    use base64::Engine;
    let blob = dpapi::protect(code.as_bytes()).ok()?;
    Some(base64::engine::general_purpose::STANDARD.encode(blob))
}

#[cfg(windows)]
fn open_code(sealed: &str) -> Option<String> {
    use base64::Engine;
    let blob = base64::engine::general_purpose::STANDARD.decode(sealed).ok()?;
    String::from_utf8(dpapi::unprotect(&blob).ok()?).ok()
}

#[cfg(not(windows))]
fn seal_code(_code: &str) -> Option<String> {
    None
}

#[cfg(not(windows))]
fn open_code(_sealed: &str) -> Option<String> {
    None
}

pub fn group_code(code: &str) -> String {
    code.chars()
        .collect::<Vec<_>>()
        .chunks(4)
        .map(|c| c.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}

/// 20 chars from the v1 alphabet (no look-alikes 0/O, 1/I), crypto random.
pub fn generate_pairing_code() -> String {
    let mut buf = [0u8; 64];
    let mut out = String::with_capacity(20);
    while out.len() < 20 {
        // Fail closed: a time-derived pairing code would be guessable.
        // OS randomness failing is a broken-system condition, not a
        // reason to mint a weak permanent credential.
        getrandom::fill(&mut buf).expect("OS randomness unavailable for pairing code");
        for b in buf {
            // Rejection sampling: 248 = 8*31, avoids modulo bias.
            if b < 248 && out.len() < 20 {
                out.push(PAIRING_ALPHABET[(b % 31) as usize] as char);
            }
        }
    }
    out
}

/// `%APPDATA%\RemotePcAgent` on Windows; XDG config dir elsewhere
/// (development/testing only — the shipped agent is Windows).
pub fn app_data_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        if !appdata.is_empty() {
            return PathBuf::from(appdata).join("RemotePcAgent");
        }
    }
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("RemotePcAgent");
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home).join(".config").join("RemotePcAgent")
}

pub fn config_path() -> PathBuf {
    app_data_dir().join("config.json")
}
pub fn history_path() -> PathBuf {
    app_data_dir().join("history.json")
}
pub fn gemini_key_path() -> PathBuf {
    app_data_dir().join("gemini-key.dpapi")
}

/// Provider API-key storage. On Windows: DPAPI (CurrentUser), same file
/// and format as v1, so an upgrade keeps the saved key. Elsewhere:
/// in-memory only — we never write a plaintext key to disk.
pub struct SecretStore {
    path: PathBuf,
    #[cfg(not(windows))]
    memory: std::sync::Mutex<Option<String>>,
}

impl SecretStore {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            #[cfg(not(windows))]
            memory: std::sync::Mutex::new(None),
        }
    }
    pub fn gemini() -> Self {
        Self::new(gemini_key_path())
    }

    pub fn has_key(&self) -> bool {
        self.get().is_some()
    }

    pub fn set(&self, key: &str) -> Result<(), String> {
        let key = key.trim();
        if key.is_empty() {
            return Err("empty key".to_string());
        }
        #[cfg(windows)]
        {
            let blob = dpapi::protect(key.as_bytes())?;
            if let Some(parent) = self.path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::write(&self.path, blob).map_err(|e| e.to_string())
        }
        #[cfg(not(windows))]
        {
            let _ = &self.path;
            *self.memory.lock().unwrap() = Some(key.to_string());
            Ok(())
        }
    }

    pub fn get(&self) -> Option<String> {
        #[cfg(windows)]
        {
            let blob = std::fs::read(&self.path).ok()?;
            let plain = dpapi::unprotect(&blob).ok()?;
            let s = String::from_utf8(plain).ok()?;
            let s = s.trim().to_string();
            if s.is_empty() { None } else { Some(s) }
        }
        #[cfg(not(windows))]
        {
            self.memory.lock().unwrap().clone()
        }
    }

    pub fn remove(&self) {
        #[cfg(windows)]
        {
            let _ = std::fs::remove_file(&self.path);
        }
        #[cfg(not(windows))]
        {
            *self.memory.lock().unwrap() = None;
        }
    }
}

#[cfg(windows)]
mod dpapi {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN,
    };

    fn run(data: &[u8], protect: bool) -> Result<Vec<u8>, String> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr() as *mut u8,
        };
        let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
        unsafe {
            let result = if protect {
                CryptProtectData(
                    &input,
                    None,
                    None,
                    None,
                    None,
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            } else {
                CryptUnprotectData(
                    &input,
                    None,
                    None,
                    None,
                    None,
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            };
            result.map_err(|e| format!("DPAPI failed: {e}"))?;
            let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
            let _ = LocalFree(Some(HLOCAL(output.pbData as *mut core::ffi::c_void)));
            Ok(bytes)
        }
    }

    pub fn protect(data: &[u8]) -> Result<Vec<u8>, String> {
        run(data, true)
    }
    pub fn unprotect(data: &[u8]) -> Result<Vec<u8>, String> {
        run(data, false)
    }
}

/// Verify a Gemini key the v1 way: list models with the key in a header
/// (never in the URL, never logged). Blocking; call from a worker thread.
pub fn verify_gemini_key(key: &str) -> Result<(), String> {
    let agent = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(15))
        .build();
    match agent
        .get("https://generativelanguage.googleapis.com/v1beta/models?pageSize=1")
        .set("x-goog-api-key", key.trim())
        .call()
    {
        Ok(_) => Ok(()),
        Err(ureq::Error::Status(code, _)) if matches!(code, 400 | 401 | 403) => {
            Err("key rejected".to_string())
        }
        Err(ureq::Error::Status(code, _)) => Err(format!("verify failed (HTTP {code})")),
        Err(_) => Err("no internet".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_code_shape() {
        for _ in 0..50 {
            let code = generate_pairing_code();
            assert_eq!(code.chars().count(), 20);
            assert!(code.bytes().all(|b| PAIRING_ALPHABET.contains(&b)));
        }
        assert_eq!(group_code("ABCDEFGHJKLMNPQRSTUV"), "ABCD EFGH JKLM NPQR STUV");
    }

    #[test]
    fn config_roundtrip_preserves_unknown_and_short_code() {
        let dir = std::env::temp_dir().join(format!("rpca-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        std::fs::write(
            &path,
            r#"{"pairingCode":"SHORT123","language":"bn","port":9000,"futureKey":{"x":1}}"#,
        )
        .unwrap();
        let cfg = AgentConfig::load(&path);
        assert_eq!(cfg.pairing_code, "SHORT123", "short code not replaced");
        assert_eq!(cfg.port, 9000);
        assert!(cfg.mask_sensitive, "default on");
        cfg.save(&path).unwrap();
        let raw: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(raw["futureKey"]["x"], 1, "unknown key preserved");
        assert_eq!(raw["wakePollIntervalMinutes"], 5);
        if cfg!(windows) {
            let text = std::fs::read_to_string(&path).unwrap();
            assert!(!text.contains("SHORT123"), "the code is readable on disk");
        }
        assert_eq!(AgentConfig::load(&path).pairing_code, "SHORT123", "still the same code");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn broken_config_repairs() {
        let dir = std::env::temp_dir().join(format!("rpca-cfg2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        std::fs::write(&path, "not json").unwrap();
        let cfg = AgentConfig::load(&path);
        assert_eq!(cfg.pairing_code.chars().count(), 20);
        assert_eq!(cfg.port, DEFAULT_PORT);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
