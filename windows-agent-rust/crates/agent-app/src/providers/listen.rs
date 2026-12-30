//! Hearing an AI's answer while it is still being written, so that the
//! first step can start before the last word is there.
//!
//! A provider call runs on one thread from the question to the answer.
//! The one who asks leaves an ear on that thread; whoever reads the
//! answer calls [`heard`] with everything written so far.

use std::cell::RefCell;
use std::io::BufRead;

type Ear = Box<dyn Fn(&str)>;

thread_local! {
    static EAR: RefCell<Option<Ear>> = const { RefCell::new(None) };
}

pub fn while_listening<T>(ear: Option<Ear>, work: impl FnOnce() -> T) -> T {
    EAR.with(|e| *e.borrow_mut() = ear);
    let out = work();
    EAR.with(|e| *e.borrow_mut() = None);
    out
}

/// Does anybody want the answer in pieces?
pub fn active() -> bool {
    EAR.with(|e| e.borrow().is_some())
}

pub fn heard(so_far: &str) {
    EAR.with(|e| {
        if let Some(ear) = &*e.borrow() {
            ear(so_far);
        }
    });
}

/// Read an event stream (`data: {...}` lines) to its end. `piece` finds
/// the new words in one event.
pub fn read_events(
    who: &str,
    reader: impl BufRead,
    piece: impl Fn(&serde_json::Value) -> String,
) -> Result<String, String> {
    let mut text = String::new();
    for line in reader.lines() {
        let line = line.map_err(|_| format!("The {who} answer stopped early. Try again."))?;
        let Some(data) = line.strip_prefix("data:") else { continue };
        let Ok(event) = serde_json::from_str::<serde_json::Value>(data.trim()) else { continue };
        if event.get("error").is_some_and(|e| !e.is_null()) {
            let said = super::provider_message_from_body(&event.to_string());
            return Err(format!("{who} could not answer: {}", super::sanitize_provider_text(&said, "")));
        }
        let new = piece(&event);
        if !new.is_empty() {
            text.push_str(&new);
            heard(&text);
        }
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn the_answer_is_heard_piece_by_piece() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let ear = seen.clone();
        let stream = "event: x\ndata: {\"t\":\"one \"}\n\ndata: {}\ndata: {\"t\":\"two\"}\ndata: [DONE]\n";
        let read = || read_events("Test", stream.as_bytes(), |e| e["t"].as_str().unwrap_or("").into());
        let whole = while_listening(Some(Box::new(move |s| ear.borrow_mut().push(s.to_string()))), || {
            assert!(active());
            read()
        });
        assert_eq!(whole.unwrap(), "one two");
        assert_eq!(*seen.borrow(), ["one ", "one two"]);
        assert!(!active());
        read().unwrap();
        assert_eq!(seen.borrow().len(), 2, "nobody listens any more");
    }

    #[test]
    fn an_error_in_the_stream_is_an_error() {
        let stream = "data: {\"t\":\"a\"}\ndata: {\"error\":{\"message\":\"overloaded\"}}\n";
        let said = read_events("Test", stream.as_bytes(), |e| e["t"].as_str().unwrap_or("").into());
        assert!(said.unwrap_err().contains("overloaded"));
    }
}
