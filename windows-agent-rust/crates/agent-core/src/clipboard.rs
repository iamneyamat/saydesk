//! What is copied on the PC can be pasted on the phone, and the other
//! way round. Off until the user turns it on. Text only, and never what
//! a password manager copied (it marks that itself).

use serde_json::json;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use crate::dispatcher::Dispatcher;

/// Longer texts stay where they are.
pub const LONGEST: usize = 100_000;
const LOOK_EVERY: Duration = Duration::from_millis(700);

/// Remembers the last text that went over, so that it does not come
/// straight back.
#[derive(Default)]
pub struct Shared {
    last: Mutex<Option<String>>,
}

impl Shared {
    /// The phone copied this. Should the PC take it?
    pub fn from_phone(&self, text: &str) -> bool {
        self.is_new(text)
    }

    /// This was copied on the PC. Should the phone get it?
    pub fn from_pc(&self, text: &str) -> bool {
        self.is_new(text)
    }

    fn is_new(&self, text: &str) -> bool {
        if text.trim().is_empty() || text.chars().count() > LONGEST {
            return false;
        }
        // Windows and Android end lines differently.
        let same = text.replace("\r\n", "\n");
        let mut last = self.last.lock().unwrap();
        if last.as_deref() == Some(same.as_str()) {
            return false;
        }
        *last = Some(same);
        true
    }
}

/// Looks for new copies while a phone is there and the user wants it.
pub fn watch(dispatcher: &Arc<Dispatcher>) {
    let dispatcher: Weak<Dispatcher> = Arc::downgrade(dispatcher);
    tokio::spawn(async move {
        let mut seen: Option<u32> = None;
        loop {
            tokio::time::sleep(LOOK_EVERY).await;
            let Some(dispatcher) = dispatcher.upgrade() else { return };
            let phone = dispatcher.hub().is_some_and(|h| h.session_count() > 0);
            if !phone || !dispatcher.settings().clipboard_sync {
                // What was copied while it was off stays here.
                seen = None;
                continue;
            }
            let Some((number, text)) = dispatcher.platform().copied(seen) else { continue };
            let first = seen.replace(number).is_none();
            let Some(text) = text.filter(|_| !first) else { continue };
            if dispatcher.clipboard().from_pc(&text) {
                if let Some(hub) = dispatcher.hub() {
                    hub.broadcast(&json!({"type": "clipboard", "text": text}).to_string());
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_does_not_go_back_and_forth() {
        let shared = Shared::default();
        assert!(shared.from_pc("one\r\ntwo"));
        assert!(!shared.from_phone("one\ntwo"), "that is what the PC sent");
        assert!(shared.from_phone("three"));
        assert!(!shared.from_pc("three"));
        assert!(shared.from_pc("one\r\ntwo"), "copied again later");
        assert!(!shared.from_pc("  "));
        assert!(!shared.from_pc(&"x".repeat(LONGEST + 1)));
    }
}
