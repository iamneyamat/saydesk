//! Which phones use this PC. A phone gives its name and a random id
//! inside the encrypted hello.
//!
//! The id is a label, not a key: every phone holds the same pairing
//! code. So taking one phone out means a new code, which the phones that
//! are connected at that moment get over their own encrypted link.

use crate::protocol::Frame;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

const MOST_REMEMBERED: usize = 12;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Phone {
    pub id: String,
    pub name: String,
    /// Unix time in seconds.
    pub last_seen: i64,
    #[serde(skip)]
    pub connected: bool,
}

struct Here {
    id: String,
    to: mpsc::Sender<Frame>,
}

type Sink = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
pub struct Phones {
    known: Mutex<Vec<Phone>>,
    here: Mutex<HashMap<u64, Here>>,
    changed: Mutex<Option<Sink>>,
}

impl Phones {
    pub fn load(&self, saved: Option<&Value>) {
        *self.known.lock().unwrap() =
            saved.and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
    }

    pub fn to_json(&self) -> Value {
        json!(*self.known.lock().unwrap())
    }

    /// Called after every change that should survive a restart.
    pub fn on_change(&self, sink: Sink) {
        *self.changed.lock().unwrap() = Some(sink);
    }

    fn save(&self) {
        let sink = self.changed.lock().unwrap().clone();
        if let Some(sink) = sink {
            sink();
        }
    }

    /// `hello` is the phone's message, decrypted.
    pub fn arrived(&self, session: u64, hello: &serde_json::Map<String, Value>, to: mpsc::Sender<Frame>) {
        let text = |key: &str| hello.get(key).and_then(Value::as_str).unwrap_or("");
        let id = text("device");
        // An app from before this list says nothing.
        if !(8..=40).contains(&id.len()) || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return;
        }
        let name: String = text("deviceName").chars().filter(|c| !c.is_control()).take(40).collect();
        let name = if name.trim().is_empty() { "Phone".to_string() } else { name.trim().to_string() };
        self.here.lock().unwrap().insert(session, Here { id: id.into(), to });
        {
            let mut known = self.known.lock().unwrap();
            known.retain(|phone| phone.id != id);
            let last_seen = chrono::Utc::now().timestamp();
            known.insert(0, Phone { id: id.into(), name, last_seen, connected: false });
            known.truncate(MOST_REMEMBERED);
        }
        self.save();
    }

    pub fn left(&self, session: u64) {
        self.here.lock().unwrap().remove(&session);
    }

    /// Newest first.
    pub fn list(&self) -> Vec<Phone> {
        let here = self.here.lock().unwrap();
        let mut phones = self.known.lock().unwrap().clone();
        for phone in &mut phones {
            phone.connected = here.values().any(|h| h.id == phone.id);
        }
        phones
    }

    /// Tell the new code to every connected phone except `without`, and
    /// forget the ones that did not hear it: they have to scan again.
    pub fn move_to_new_code(&self, code: &str, without: &str) {
        let frame = json!({"type": "new_code", "code": code}).to_string();
        let told: Vec<String> = self
            .here
            .lock()
            .unwrap()
            .values()
            .filter(|h| h.id != without)
            .filter(|h| h.to.try_send(Frame::Text(frame.clone())).is_ok())
            .map(|h| h.id.clone())
            .collect();
        self.known.lock().unwrap().retain(|phone| told.contains(&phone.id));
        self.save();
    }

    pub fn forget_all(&self) {
        self.known.lock().unwrap().clear();
        self.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hello(id: &str, name: &str) -> serde_json::Map<String, Value> {
        json!({"device": id, "deviceName": name}).as_object().cloned().unwrap()
    }

    #[test]
    fn only_the_phones_that_stay_get_the_new_code() {
        let phones = Phones::default();
        let (mine, mut mine_hears) = mpsc::channel(4);
        let (lost, mut lost_hears) = mpsc::channel(4);
        let (away, _) = mpsc::channel(4);
        phones.arrived(1, &hello("aaaaaaaa", "My phone"), mine);
        phones.arrived(2, &hello("bbbbbbbb", "Lost\u{7} phone"), lost);
        phones.arrived(3, &hello("cccccccc", ""), away);
        phones.left(3);
        let list = phones.list();
        assert_eq!(
            list.iter().map(|p| (p.name.as_str(), p.connected)).collect::<Vec<_>>(),
            [("Phone", false), ("Lost phone", true), ("My phone", true)],
        );
        phones.move_to_new_code("NEWCODE", "bbbbbbbb");
        let Ok(Frame::Text(frame)) = mine_hears.try_recv() else { panic!("not told") };
        assert!(frame.contains("NEWCODE"));
        assert!(lost_hears.try_recv().is_err(), "the removed phone must not hear it");
        assert_eq!(phones.list().len(), 1);
    }

    #[test]
    fn a_strange_id_is_not_listed_and_the_list_survives_a_restart() {
        let phones = Phones::default();
        let (to, _keep) = mpsc::channel(4);
        phones.arrived(1, &hello("short", "x"), to.clone());
        phones.arrived(2, &hello("not a plain id", "x"), to.clone());
        assert!(phones.list().is_empty());
        phones.arrived(3, &hello("aaaaaaaa", "One"), to);
        let again = Phones::default();
        again.load(Some(&phones.to_json()));
        assert_eq!(again.list()[0].name, "One");
        assert!(!again.list()[0].connected);
    }
}
