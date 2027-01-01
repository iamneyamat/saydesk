//! Action log: `logs/actions-YYYY-MM-DD.log`, one JSON object per line
//! (v1 shape). Params named text/content, or any string >200 chars, are
//! replaced with "[<length> chars]" so typed/clipboard content and API
//! keys never land in the log.

use serde_json::{json, Map, Value};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::SystemTime;

/// A SayDesk file action that can be reversed exactly. Recorded by
/// the dispatcher after a successful command; `undo_last` reverses
/// the most recent one. Clicks, typing and deletions are NOT here:
/// they cannot be undone honestly, and the undo command says so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReversibleAction {
    /// File/folder renamed (or moved) from `from` to `to`.
    Renamed { from: PathBuf, to: PathBuf },
    /// File/folder moved from `from` to `to` (no move command yet;
    /// recorded through `record_reversible` when one lands).
    Moved { from: PathBuf, to: PathBuf },
    /// Folder SayDesk created; undo removes it only while empty.
    CreatedFolder { path: PathBuf },
    /// File SayDesk created (e.g. a zip archive); undo deletes it.
    /// Only recorded when the file did not exist before, so undo
    /// never deletes a pre-existing file. `made` is when it was
    /// written: what the user wrote in it afterwards stays.
    CreatedFile { path: PathBuf, made: Option<SystemTime> },
}

/// When this file was last written.
pub fn written(path: &std::path::Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|file| file.modified()).ok()
}

impl ReversibleAction {
    pub fn describe(&self) -> String {
        match self {
            ReversibleAction::Renamed { from, to } => {
                format!("rename of \"{}\" to \"{}\"", from.display(), to.display())
            }
            ReversibleAction::Moved { from, to } => {
                format!("move of \"{}\" to \"{}\"", from.display(), to.display())
            }
            ReversibleAction::CreatedFolder { path } => {
                format!("created folder \"{}\"", path.display())
            }
            ReversibleAction::CreatedFile { path, .. } => {
                format!("created file \"{}\"", path.display())
            }
        }
    }

    /// Reverse this action. Err message is user-facing and honest
    /// about why it could not be reversed.
    pub fn undo(&self) -> Result<String, String> {
        match self {
            ReversibleAction::Renamed { from, to }
            | ReversibleAction::Moved { from, to } => {
                if !to.exists() {
                    return Err(format!(
                        "\"{}\" is no longer there, so the {} cannot be undone.",
                        to.display(),
                        if matches!(self, ReversibleAction::Renamed { .. }) {
                            "rename"
                        } else {
                            "move"
                        }
                    ));
                }
                if from.exists() {
                    return Err(format!(
                        "\"{}\" already exists, so undoing would overwrite it. Nothing was changed.",
                        from.display()
                    ));
                }
                std::fs::rename(to, from).map_err(|e| {
                    format!("Could not move \"{}\" back: {e}", to.display())
                })?;
                Ok(format!("Undone: \"{}\" is back to \"{}\".", to.display(), from.display()))
            }
            ReversibleAction::CreatedFolder { path } => {
                if !path.exists() {
                    return Err(format!(
                        "Folder \"{}\" is already gone, so there is nothing to undo.",
                        path.display()
                    ));
                }
                // remove_dir fails on a non-empty folder: undo must
                // never delete files the user put inside afterwards.
                std::fs::remove_dir(path).map_err(|_| {
                    format!(
                        "Folder \"{}\" is not empty now, so I did not delete it. \
                         Empty it yourself if you want it gone.",
                        path.display()
                    )
                })?;
                Ok(format!("Undone: created folder \"{}\" removed.", path.display()))
            }
            ReversibleAction::CreatedFile { path, made } => {
                if !path.exists() {
                    return Err(format!(
                        "\"{}\" is already gone, so there is nothing to undo.",
                        path.display()
                    ));
                }
                if written(path) != *made {
                    return Err(format!(
                        "File \"{}\" was changed after it was made, so I did not delete it.",
                        path.display()
                    ));
                }
                std::fs::remove_file(path)
                    .map_err(|e| format!("Could not delete \"{}\": {e}", path.display()))?;
                Ok(format!("Undone: created file \"{}\" deleted.", path.display()))
            }
        }
    }
}

/// How many reversible actions are remembered for undo.
pub const MAX_REVERSIBLE_ACTIONS: usize = 50;

pub struct ActionLog {
    dir: PathBuf,
    lock: Mutex<()>,
    reversible: Mutex<Vec<ReversibleAction>>,
    connection: Mutex<VecDeque<String>>,
}

impl ActionLog {
    /// Beside the exe (v1), falling back to CWD `logs/`.
    pub fn default_dir() -> PathBuf {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("logs")))
            .unwrap_or_else(|| PathBuf::from("logs"))
    }

    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            lock: Mutex::new(()),
            reversible: Mutex::new(Vec::new()),
            connection: Mutex::new(VecDeque::new()),
        }
    }

    /// Remember a reversible file action for `undo_last`.
    pub fn record_reversible(&self, action: ReversibleAction) {
        let mut stack = self.reversible.lock().unwrap();
        stack.push(action);
        if stack.len() > MAX_REVERSIBLE_ACTIONS {
            let drop = stack.len() - MAX_REVERSIBLE_ACTIONS;
            stack.drain(..drop);
        }
    }

    pub fn reversible_len(&self) -> usize {
        self.reversible.lock().unwrap().len()
    }

    /// The most recent reversible action, without removing it.
    pub fn last_reversible(&self) -> Option<ReversibleAction> {
        self.reversible.lock().unwrap().last().cloned()
    }

    /// Undo the most recent reversible action.
    /// `Ok(None)` = nothing reversible is recorded.
    /// On success the entry is removed; on failure it is also
    /// removed when its target is simply gone (stale), but kept
    /// when undoing would overwrite something or delete a
    /// non-empty folder, so the user can fix that and retry.
    pub fn undo_last(&self) -> Result<Option<String>, String> {
        let Some(action) = self.last_reversible() else {
            return Ok(None);
        };
        match action.undo() {
            Ok(message) => {
                self.reversible.lock().unwrap().pop();
                Ok(Some(message))
            }
            Err(message) => {
                if message.contains("already gone") || message.contains("no longer there") {
                    self.reversible.lock().unwrap().pop();
                }
                Err(message)
            }
        }
    }

    pub fn log(
        &self,
        id: &str,
        source: &str,
        command: Option<&str>,
        text: Option<&str>,
        params: &Map<String, Value>,
        ok: bool,
        message: &str,
        duration_ms: u128,
    ) {
        let entry = json!({
            "time": crate::protocol::now_iso8601(),
            "id": id,
            "source": source,
            "command": command,
            "text": text.map(|t| format!("[{} chars]", t.chars().count())),
            "params": redact_params(params),
            "ok": ok,
            "message": truncate(message, 300),
            "durationMs": duration_ms as u64,
        });
        let _guard = self.lock.lock().unwrap();
        let _ = std::fs::create_dir_all(&self.dir);
        let file = self.dir.join(format!(
            "actions-{}.log",
            chrono::Local::now().format("%Y-%m-%d")
        ));
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
            let _ = writeln!(f, "{entry}");
        }
    }

    /// Connection log: `logs/connection-YYYY-MM-DD.log`, one JSON
    /// object per line. Says when the phone or relay connected, when
    /// and why it dropped, and what was tried next. Room ids, codes
    /// and command text never land here.
    pub fn connection(&self, event: &str, detail: &str) {
        let detail = truncate(&scrub_room(detail), 300);
        let entry = json!({
            "time": crate::protocol::now_iso8601(),
            "event": event,
            "detail": detail,
        });
        {
            let mut recent = self.connection.lock().unwrap();
            recent.push_back(entry.to_string());
            while recent.len() > 100 {
                recent.pop_front();
            }
        }
        let _guard = self.lock.lock().unwrap();
        let _ = std::fs::create_dir_all(&self.dir);
        let file = self.dir.join(format!(
            "connection-{}.log",
            chrono::Local::now().format("%Y-%m-%d")
        ));
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
            let _ = writeln!(f, "{entry}");
        }
    }

    /// Connection events of this run, oldest first.
    pub fn recent_connection(&self) -> Vec<String> {
        self.connection.lock().unwrap().iter().cloned().collect()
    }

    /// Last `n` lines of today's log, newest first (GUI recent actions).
    pub fn recent(&self, n: usize) -> Vec<String> {
        let file = self.dir.join(format!(
            "actions-{}.log",
            chrono::Local::now().format("%Y-%m-%d")
        ));
        let Ok(text) = std::fs::read_to_string(file) else { return Vec::new() };
        let mut lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
        lines.reverse();
        lines.truncate(n);
        lines
    }
}

/// Hide the relay room id that network errors quote inside URLs.
fn scrub_room(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find("room=") {
        let start = pos + "room=".len();
        out.push_str(&rest[..start]);
        out.push_str("***");
        let tail = &rest[start..];
        let end = tail
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
            .unwrap_or(tail.len());
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

fn truncate(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

pub fn redact_params(params: &Map<String, Value>) -> Value {
    let mut out = Map::new();
    for (k, v) in params {
        let redacted = match v {
            Value::String(s) if k == "text" || k == "content" || s.chars().count() > 200 => {
                json!(format!("[{} chars]", s.chars().count()))
            }
            other => other.clone(),
        };
        out.insert(k.clone(), redacted);
    }
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_log_hides_the_room() {
        assert_eq!(
            scrub_room("https://r.dev/register?room=b7bdaf6d9a8f: timed out"),
            "https://r.dev/register?room=***: timed out"
        );
        assert_eq!(scrub_room("no secrets here"), "no secrets here");
    }

    #[test]
    fn redaction() {
        let mut p = Map::new();
        p.insert("text".into(), json!("my secret typed text"));
        p.insert("name".into(), json!("chrome"));
        p.insert("long".into(), json!("x".repeat(250)));
        let r = redact_params(&p);
        assert_eq!(r["text"], "[20 chars]");
        assert_eq!(r["name"], "chrome");
        assert_eq!(r["long"], "[250 chars]");
    }
}
