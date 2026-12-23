//! Command delivery ledger: no command is silently lost, and no
//! command runs twice.
//!
//! The phone gives every command a unique id and sets `needAck`. The
//! PC answers `ack` at once, remembers the id, and keeps the result.
//! When the connection drops the phone sends the same id again after
//! it reconnects: a running command keeps running and its result goes
//! to the new connection, a finished one is answered from memory.
//! Phones that do not set `needAck` get the older behaviour.

use crate::protocol::Frame;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// How long a finished result can still be asked for again.
const KEEP_FINISHED: Duration = Duration::from_secs(20 * 60);
/// Newest finished results kept.
const MAX_FINISHED: usize = 100;
/// Bigger results (screenshots) keep only their first frame.
const MAX_KEPT_BYTES: usize = 512 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum Begin {
    /// First time this id is seen: run it.
    New,
    /// Already running; its result will also go to this connection.
    Running,
    /// Already finished; these are its result frames.
    Finished(Vec<String>),
}

enum State {
    Running(Vec<mpsc::Sender<Frame>>),
    Finished { at: Instant, frames: Vec<String> },
}

#[derive(Default)]
pub struct CommandLedger {
    entries: Mutex<HashMap<String, State>>,
}

impl CommandLedger {
    pub fn begin(&self, id: &str, reply_to: &mpsc::Sender<Frame>) -> Begin {
        let mut entries = self.entries.lock().unwrap();
        entries.retain(|_, state| match state {
            State::Running(_) => true,
            State::Finished { at, .. } => at.elapsed() < KEEP_FINISHED,
        });
        match entries.get_mut(id) {
            Some(State::Running(waiters)) => {
                waiters.retain(|w| !w.is_closed());
                if !waiters.iter().any(|w| w.same_channel(reply_to)) {
                    waiters.push(reply_to.clone());
                }
                Begin::Running
            }
            Some(State::Finished { frames, .. }) => Begin::Finished(frames.clone()),
            None => {
                entries.insert(id.to_string(), State::Running(vec![reply_to.clone()]));
                Begin::New
            }
        }
    }

    /// Whether this id is running or has a kept result.
    pub fn knows(&self, id: &str) -> bool {
        self.entries.lock().unwrap().contains_key(id)
    }

    /// Store the result and return every live connection waiting for it.
    pub fn finish(&self, id: &str, frames: &[String]) -> Vec<mpsc::Sender<Frame>> {
        let mut entries = self.entries.lock().unwrap();
        let waiters = match entries.remove(id) {
            Some(State::Running(waiters)) => waiters,
            _ => Vec::new(),
        };
        let total: usize = frames.iter().map(|f| f.len()).sum();
        let kept = if total <= MAX_KEPT_BYTES {
            frames.to_vec()
        } else {
            frames.iter().take(1).filter(|f| f.len() <= MAX_KEPT_BYTES).cloned().collect()
        };
        entries.insert(id.to_string(), State::Finished { at: Instant::now(), frames: kept });
        let mut finished: Vec<(String, Instant)> = entries
            .iter()
            .filter_map(|(k, s)| match s {
                State::Finished { at, .. } => Some((k.clone(), *at)),
                State::Running(_) => None,
            })
            .collect();
        if finished.len() > MAX_FINISHED {
            finished.sort_by_key(|(_, at)| *at);
            let extra = finished.len() - MAX_FINISHED;
            for (old, _) in finished.into_iter().take(extra) {
                entries.remove(&old);
            }
        }
        waiters.into_iter().filter(|w| !w.is_closed()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resent_command_never_runs_twice() {
        let ledger = CommandLedger::default();
        let (first, first_rx) = mpsc::channel(8);
        assert_eq!(ledger.begin("c1", &first), Begin::New);
        // Connection drops; the phone sends the same id again.
        drop(first_rx);
        let (second, _second_rx) = mpsc::channel(8);
        assert_eq!(ledger.begin("c1", &second), Begin::Running);
        let waiting = ledger.finish("c1", &["done".to_string()]);
        assert_eq!(waiting.len(), 1, "only the live connection gets the result");
        assert!(waiting[0].same_channel(&second));
        assert_eq!(ledger.begin("c1", &second), Begin::Finished(vec!["done".into()]));
        assert_eq!(ledger.begin("c2", &second), Begin::New);
    }

    #[test]
    fn a_big_screenshot_keeps_only_its_result_line() {
        let ledger = CommandLedger::default();
        let (tx, _rx) = mpsc::channel(8);
        ledger.begin("shot", &tx);
        ledger.finish("shot", &["ok".to_string(), "x".repeat(MAX_KEPT_BYTES + 1)]);
        assert_eq!(ledger.begin("shot", &tx), Begin::Finished(vec!["ok".into()]));
    }
}
