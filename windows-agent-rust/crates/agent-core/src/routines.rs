//! Routine learning (inventory §9.2): history.json with the exact v1
//! shape, safe-key-only storage, habit detection (>=3 days, 90-minute
//! window), proposals, and scheduler due-checks. Corrupt file -> start
//! empty, never crash.

use chrono::{Datelike, Local, NaiveDate, Timelike};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

pub const MAX_HISTORY: usize = 5000;
pub const MAX_CONSECUTIVE_FAILURES: u32 = 2;
pub const REJECT_SILENCE_DAYS: i64 = 14;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub time: String,
    pub label: String,
    pub command: String,
    pub key: Option<String>,
    pub ok: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Routine {
    pub id: String,
    pub command: String,
    pub key: String,
    pub time_minutes: u32,
    pub enabled: bool,
    pub created_at: String,
    pub last_run_date: Option<String>,
    pub consecutive_failures: u32,
}

impl Routine {
    pub fn time_hhmm(&self) -> String {
        format!("{:02}:{:02}", self.time_minutes / 60, self.time_minutes % 60)
    }
    pub fn describe(&self) -> String {
        format!("{} {} (every day at {})", self.command, self.key, self.time_hhmm())
    }
    /// Replay params from the safe key only (v1).
    pub fn replay_params(&self) -> Map<String, Value> {
        let mut p = Map::new();
        match self.command.as_str() {
            "open_app" => { p.insert("name".into(), json!(self.key)); }
            "open_url" => { p.insert("url".into(), json!(format!("https://{}", self.key))); }
            "open_folder" => { p.insert("path".into(), json!(self.key)); }
            _ => {}
        }
        p
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingProposal {
    pub id: String,
    pub command: String,
    pub key: String,
    pub time_minutes: u32,
    pub days: u32,
}

impl PendingProposal {
    pub fn message(&self) -> String {
        format!(
            "You do \"{} {}\" around {:02}:{:02} most days. Should I do it by myself from now on?",
            self.command.replace('_', " "), self.key, self.time_minutes / 60, self.time_minutes % 60
        )
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct StoreFile {
    history: Vec<HistoryEntry>,
    routines: Vec<Routine>,
    pending: Vec<PendingProposal>,
    rejected_until: HashMap<String, String>,
}

/// Only a safe key arg is ever stored (v1 §9.2). Everything else -> None,
/// so typed text/clipboard/search queries/paths never reach history.json.
pub fn safe_key(command: &str, params: &Map<String, Value>) -> Option<String> {
    let get = |k: &str| params.get(k).and_then(|v| v.as_str()).map(|s| s.trim().to_string());
    match command {
        "open_app" | "close_app" => {
            let name = get("name")?.to_lowercase();
            let base = name.rsplit(['/', '\\']).next().unwrap_or(&name);
            let base = base.strip_suffix(".exe").unwrap_or(base);
            if base.is_empty() || base.chars().count() > 60 {
                None
            } else {
                Some(base.to_string())
            }
        }
        "open_url" => {
            let url = get("url")?;
            let host = url
                .split("://").nth(1).unwrap_or(&url)
                .split(['/', '?', '#']).next().unwrap_or("")
                .split('@').last().unwrap_or("")
                .split(':').next().unwrap_or("")
                .to_lowercase();
            let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
            if host.is_empty() { None } else { Some(host) }
        }
        "open_folder" => {
            let path = get("path")?.to_lowercase();
            const KNOWN: &[&str] = &[
                "downloads", "documents", "desktop", "pictures", "music",
                "videos", "home", "ডাউনলোড", "ডকুমেন্ট", "ডেস্কটপ", "হোম",
                "recycle bin",
            ];
            if KNOWN.contains(&path.as_str()) { Some(path) } else { None }
        }
        "volume" | "brightness" | "media_control" => get("action"),
        _ => None,
    }
}

const EXCLUDED_COMMANDS: &[&str] = &[
    "stop", "ping", "help", "ai_plan", "routine_list", "routine_disable",
    "routine_enable",
    // Timers/reminders, undo and usage are one-off/meta actions:
    // never learn them as habits, never replay them on a schedule.
    "timer_set", "timer_list", "timer_cancel", "undo_last", "usage_status",
];
const DETECTABLE: &[&str] = &["open_app", "open_url", "open_folder"];

pub struct RoutineStore {
    path: PathBuf,
    inner: Mutex<StoreFile>,
}

impl RoutineStore {
    pub fn new(path: PathBuf) -> Self {
        let inner: StoreFile = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Self { path, inner: Mutex::new(inner) }
    }

    fn save_locked(&self, store: &StoreFile) {
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string(store) {
            let tmp = self.path.with_extension("json.tmp");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(&tmp, &self.path);
            }
        }
    }

    /// Record an execution; returns a new proposal when a habit is
    /// detected (dispatcher delivers it off the command path).
    pub fn record(
        &self,
        command: &str,
        params: &Map<String, Value>,
        ok: bool,
        source: &str,
    ) -> Option<PendingProposal> {
        if source == "routine" || EXCLUDED_COMMANDS.contains(&command) {
            return None;
        }
        let key = safe_key(command, params);
        let now = Local::now();
        let mut store = self.inner.lock().unwrap();
        store.history.push(HistoryEntry {
            time: now.to_rfc3339(),
            label: match &key {
                Some(k) => format!("{command}:{k}"),
                None => command.to_string(),
            },
            command: command.to_string(),
            key: key.clone(),
            ok,
        });
        if store.history.len() > MAX_HISTORY {
            let drop = store.history.len() - MAX_HISTORY;
            store.history.drain(..drop);
        }
        let proposal = if ok && DETECTABLE.contains(&command) {
            key.as_deref().and_then(|k| detect(&mut store, command, k, now.date_naive()))
        } else {
            None
        };
        self.save_locked(&store);
        proposal
    }

    pub fn resolve_proposal(&self, id: &str, approved: bool) {
        let mut store = self.inner.lock().unwrap();
        if let Some(pos) = store.pending.iter().position(|p| p.id == id) {
            let proposal = store.pending.remove(pos);
            if approved {
                store.routines.push(Routine {
                    id: proposal.id,
                    command: proposal.command,
                    key: proposal.key,
                    time_minutes: proposal.time_minutes,
                    enabled: true,
                    created_at: Local::now().to_rfc3339(),
                    last_run_date: None,
                    consecutive_failures: 0,
                });
            } else {
                let until = Local::now() + chrono::Duration::days(REJECT_SILENCE_DAYS);
                store.rejected_until.insert(
                    format!("{}|{}", proposal.command, proposal.key),
                    until.to_rfc3339(),
                );
            }
            self.save_locked(&store);
        }
    }

    pub fn list(&self) -> (Vec<Routine>, Vec<PendingProposal>) {
        let store = self.inner.lock().unwrap();
        (store.routines.clone(), store.pending.clone())
    }

    /// Toggle by id (exact) or key (case-insensitive); None target = all
    /// in the opposite state. Returns changed count. Enable resets
    /// the failure count (v1).
    pub fn toggle(&self, target: Option<&str>, enable: bool) -> usize {
        let mut store = self.inner.lock().unwrap();
        let mut changed = 0;
        for routine in &mut store.routines {
            let matches = match target {
                None => routine.enabled != enable,
                Some(t) => routine.id == t || routine.key.eq_ignore_ascii_case(t),
            };
            if matches && routine.enabled != enable {
                routine.enabled = enable;
                if enable {
                    routine.consecutive_failures = 0;
                }
                changed += 1;
            }
        }
        if changed > 0 {
            self.save_locked(&store);
        }
        changed
    }

    /// Routines due now: enabled, not run today, minute within
    /// [time, time+45]. Stamps lastRunDate BEFORE execution
    /// (crash-safe against double-run).
    pub fn take_due(&self) -> Vec<Routine> {
        let now = Local::now();
        let today = format!("{:04}-{:02}-{:02}", now.year(), now.month(), now.day());
        let minute = now.hour() * 60 + now.minute();
        let mut store = self.inner.lock().unwrap();
        let mut due = Vec::new();
        for routine in &mut store.routines {
            if routine.enabled
                && routine.last_run_date.as_deref() != Some(today.as_str())
                && minute >= routine.time_minutes
                && minute <= routine.time_minutes + 45
            {
                routine.last_run_date = Some(today.clone());
                due.push(routine.clone());
            }
        }
        if !due.is_empty() {
            self.save_locked(&store);
        }
        due
    }

    /// Record a routine run outcome; returns a notice message when the
    /// routine auto-disables after 2 consecutive failures.
    pub fn record_run(&self, id: &str, ok: bool) -> Option<String> {
        let mut store = self.inner.lock().unwrap();
        let mut notice = None;
        for routine in &mut store.routines {
            if routine.id == id {
                if ok {
                    routine.consecutive_failures = 0;
                } else {
                    routine.consecutive_failures += 1;
                    if routine.consecutive_failures >= MAX_CONSECUTIVE_FAILURES {
                        routine.enabled = false;
                        notice = Some(format!(
                            "The routine \"{}\" failed {} days in a row, so it is turned off.",
                            routine.describe(),
                            MAX_CONSECUTIVE_FAILURES
                        ));
                    }
                }
            }
        }
        self.save_locked(&store);
        notice
    }
}

/// Habit detection: successful entries, same command+key, >=3 different
/// days in last 30, best sliding 90-min window, median minute.
fn detect(
    store: &mut StoreFile,
    command: &str,
    key: &str,
    today: NaiveDate,
) -> Option<PendingProposal> {
    if store.routines.iter().any(|r| r.command == command && r.key == key) {
        return None;
    }
    if store.pending.iter().any(|p| p.command == command && p.key == key) {
        return None;
    }
    if let Some(until) = store.rejected_until.get(&format!("{command}|{key}")) {
        if let Ok(until) = chrono::DateTime::parse_from_rfc3339(until) {
            if until > Local::now() {
                return None;
            }
        }
    }
    // One point per day: first occurrence.
    let mut per_day: Vec<(NaiveDate, u32)> = Vec::new();
    for entry in &store.history {
        if !entry.ok || entry.command != command || entry.key.as_deref() != Some(key) {
            continue;
        }
        let Ok(t) = chrono::DateTime::parse_from_rfc3339(&entry.time) else { continue };
        let date = t.date_naive();
        if (today - date).num_days() > 30 || date > today {
            continue;
        }
        if per_day.iter().any(|(d, _)| *d == date) {
            continue;
        }
        per_day.push((date, t.hour() * 60 + t.minute()));
    }
    if per_day.len() < 3 {
        return None;
    }
    // Best 90-minute window starting at an occurrence.
    let mut best: Vec<u32> = Vec::new();
    for (_, start) in &per_day {
        let window: Vec<u32> = per_day
            .iter()
            .map(|(_, m)| *m)
            .filter(|m| *m >= *start && *m <= start + 90)
            .collect();
        if window.len() > best.len() {
            best = window;
        }
    }
    if best.len() < 3 {
        return None;
    }
    best.sort_unstable();
    let median = best[best.len() / 2];
    let proposal = PendingProposal {
        id: crate::protocol::short_id(),
        command: command.to_string(),
        key: key.to_string(),
        time_minutes: median,
        days: best.len() as u32,
    };
    store.pending.push(proposal.clone());
    Some(proposal)
}

/// Routine text interception (before the parser, v1): text containing
/// routine/রুটিন -> disable/enable/list. Target = existing routine key
/// found as substring of the lowercased text.
pub fn routine_text_command(
    text: &str,
    known_keys: &[String],
) -> Option<(String, Map<String, Value>)> {
    let lower = text.to_lowercase();
    if !lower.contains("routine") && !lower.contains("রুটিন") {
        return None;
    }
    let target = known_keys
        .iter()
        .find(|k| lower.contains(&k.to_lowercase()))
        .cloned();
    let mut params = Map::new();
    if let Some(t) = target {
        params.insert("target".into(), json!(t));
    }
    let command = if lower.contains("বন্ধ") || lower.contains("off") || lower.contains("disable") {
        "routine_disable"
    } else if lower.contains("চালু") || lower.contains("on") || lower.contains("enable") {
        "routine_enable"
    } else {
        "routine_list"
    };
    Some((command.to_string(), params))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store() -> (RoutineStore, PathBuf) {
        let path = std::env::temp_dir()
            .join(format!("rpca-hist-{}-{}.json", std::process::id(), crate::protocol::short_id()));
        (RoutineStore::new(path.clone()), path)
    }

    #[test]
    fn safe_keys_only() {
        let p = |v: Value| v.as_object().unwrap().clone();
        assert_eq!(safe_key("open_app", &p(json!({"name": "Chrome.exe"}))).as_deref(), Some("chrome"));
        assert_eq!(safe_key("open_url", &p(json!({"url": "https://www.youtube.com/watch?v=secret"}))).as_deref(), Some("youtube.com"));
        assert_eq!(safe_key("type_text", &p(json!({"text": "secret"}))), None);
        assert_eq!(safe_key("clipboard_set", &p(json!({"text": "secret"}))), None);
        assert_eq!(safe_key("open_folder", &p(json!({"path": "C:\\Users\\x\\private"}))), None);
        assert_eq!(safe_key("open_folder", &p(json!({"path": "downloads"}))).as_deref(), Some("downloads"));
    }

    #[test]
    fn habit_detection_and_toggle() {
        let (_store, path) = temp_store();
        // Seed 3 days of history directly in the file shape.
        let mut entries = Vec::new();
        for days_ago in [2, 1, 0] {
            let t = Local::now() - chrono::Duration::days(days_ago);
            entries.push(json!({
                "time": t.to_rfc3339(), "label": "open_app:chrome",
                "command": "open_app", "key": "chrome", "ok": true,
            }));
        }
        std::fs::write(&path, json!({"history": entries, "routines": [], "pending": [], "rejectedUntil": {}}).to_string()).unwrap();
        let store = RoutineStore::new(path.clone());
        let params = json!({"name": "chrome"}).as_object().unwrap().clone();
        let proposal = store.record("open_app", &params, true, "phone");
        assert!(proposal.is_some(), "3-day habit should propose");
        let proposal = proposal.unwrap();
        store.resolve_proposal(&proposal.id, true);
        let (routines, pending) = store.list();
        assert_eq!(routines.len(), 1);
        assert!(pending.is_empty());
        assert_eq!(store.toggle(Some("chrome"), false), 1);
        assert_eq!(store.toggle(None, true), 1);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn corrupt_history_starts_empty() {
        let path = std::env::temp_dir().join(format!("rpca-hist-bad-{}.json", std::process::id()));
        std::fs::write(&path, "{{{").unwrap();
        let store = RoutineStore::new(path.clone());
        assert!(store.list().0.is_empty());
        let _ = std::fs::remove_file(&path);
    }
}
