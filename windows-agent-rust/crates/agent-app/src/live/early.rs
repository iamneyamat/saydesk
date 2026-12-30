//! Starts before the sentence is over. "Open Chrome and search for
//! train times": Chrome can be opening while the rest is being said.
//!
//! Only opening something is done this early: it harms nothing when
//! the sentence turns out differently. All else waits for the whole
//! sentence and the AI.

use std::time::{Duration, Instant};

use agent_core::phrases::{self, Reading};
use serde_json::Value;

/// So long the AI may ask for what is already done.
const REMEMBERED: Duration = Duration::from_secs(30);

const JOINTS: &[&str] = &[
    "and", "then", "and then", "আর", "তারপর", "তারপরে", "এবং", "এরপর", "ar", "tarpor", "tarpore", "ebong",
];
const NOT: &[&str] = &["don't", "dont", "not", "never", "না", "নয়", "na"];

fn words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|w| w.trim_matches(|c: char| ".,!?।;:\"'“”".contains(c)).to_lowercase())
        .filter(|w| !w.is_empty())
        .collect()
}

fn opens(text: &str) -> Option<(String, Value)> {
    let Reading::Run(steps) = phrases::read(text) else { return None };
    let first = steps.first()?;
    matches!(first.command.as_str(), "open_app" | "open_folder" | "open_url")
        .then(|| (first.command.clone(), Value::Object(first.params.clone())))
}

/// The first thing to open in what was said so far. While the user
/// still talks, only when a next part has begun: "open Google" may
/// become "open Google Drive".
pub fn first_step(said: &str, still_talking: bool) -> Option<(String, Value)> {
    let all = words(said);
    if all.is_empty() || all.iter().any(|w| NOT.contains(&w.as_str())) {
        return None;
    }
    let joint = all.iter().position(|w| JOINTS.contains(&w.as_str())).filter(|at| *at > 0);
    match joint {
        // "Open Word and Excel": without a verb after it, both belong
        // to "open", and the first one is still right.
        Some(at) => opens(&all[..at].join(" ")),
        None if still_talking => None,
        None => opens(said),
    }
}

/// A whole short command, so there is nothing to wait for. Not for
/// writing: there the next words belong to the text.
pub fn complete(said: &str) -> bool {
    let all = words(said);
    let Some(last) = all.last() else { return false };
    if JOINTS.contains(&last.as_str()) || all.len() > 12 {
        return false;
    }
    match phrases::read(said) {
        Reading::Run(steps) => {
            !steps.is_empty() && steps.iter().all(|s| !matches!(s.command.as_str(), "type_text" | "clipboard_set"))
        }
        _ => false,
    }
}

/// What the thing to open is called, whatever the parameter's name.
fn thing(args: &Value) -> String {
    let text = ["name", "path", "url"].iter().find_map(|k| args[*k].as_str()).unwrap_or_default();
    let text = text.trim().to_lowercase();
    text.trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("www.")
        .trim_end_matches('/').to_string()
}

/// Things opened early, until the AI asks for them too.
#[derive(Default)]
pub struct HeadStart {
    begun: Option<(String, Value)>,
    done: Vec<(String, Value, String, Instant)>,
}

impl HeadStart {
    /// Something was opened for this sentence already.
    pub fn busy(&self) -> bool {
        self.begun.is_some()
    }

    /// Not twice for one sentence.
    pub fn begin(&mut self, step: &(String, Value)) -> bool {
        if self.begun.is_some() {
            return false;
        }
        self.begun = Some(step.clone());
        true
    }

    pub fn finished(&mut self, ok: bool, said: &str) {
        if let (true, Some((name, args))) = (ok, &self.begun) {
            self.done.push((name.clone(), args.clone(), said.to_string(), Instant::now()));
        }
    }

    /// The AI is done with this sentence.
    pub fn next_sentence(&mut self) {
        self.begun = None;
    }

    /// The answer for the AI when this is already done.
    pub fn answer(&mut self, name: &str, args: &Value) -> Option<String> {
        self.done.retain(|d| d.3.elapsed() < REMEMBERED);
        let wanted = thing(args);
        let at = self.done.iter().position(|(n, a, ..)| {
            let have = thing(a);
            n == name && !have.is_empty() && !wanted.is_empty()
                && (have == wanted || (name == "open_app" && (have.contains(&wanted) || wanted.contains(&have))))
        })?;
        Some(format!("{} It was opened while the user was still talking.", self.done.remove(at).2))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn begins(said: &str, talking: bool) -> Option<String> {
        first_step(said, talking).map(|(name, args)| format!("{name} {}", thing(&args)))
    }

    #[test]
    fn opens_the_first_thing_while_the_rest_is_being_said() {
        assert_eq!(begins("Open Chrome and", true).as_deref(), Some("open_app chrome"));
        assert_eq!(begins("Open Chrome and search for train times", true).as_deref(), Some("open_app chrome"));
        assert!(begins("Notepad খোলো তারপর", true).is_some_and(|b| b.starts_with("open_app notepad")));
        // The name may go on.
        assert_eq!(begins("Open Google", true), None);
        assert_eq!(begins("Open Chrome", false).as_deref(), Some("open_app chrome"));
    }

    #[test]
    fn nothing_but_opening_begins_early() {
        for said in [
            "Close Chrome and", "Shut down the PC and", "Don't open Chrome and", "Chrome খোলো না আর",
            "Type open Chrome and", "Delete the file and", "What is open and", "and",
        ] {
            assert_eq!(begins(said, true), None, "{said}");
        }
    }

    #[test]
    fn a_whole_short_command_needs_no_waiting() {
        for said in ["Open Chrome.", "Volume up", "Scroll down", "Chrome খোলো"] {
            assert!(complete(said), "{said}");
        }
        for said in ["Open Chrome and", "Write dear sir", "I was thinking about", "", "Open Chrome আর"] {
            assert!(!complete(said), "{said}");
        }
    }

    #[test]
    fn what_is_open_is_not_opened_again() {
        let mut start = HeadStart::default();
        let step = ("open_app".to_string(), json!({ "name": "chrome" }));
        assert!(start.begin(&step));
        assert!(!start.begin(&step), "once for a sentence");
        start.finished(true, "Opened Chrome.");
        assert_eq!(start.answer("open_app", &json!({ "name": "Notepad" })), None);
        assert!(start.answer("open_app", &json!({ "name": "Google Chrome" })).unwrap().starts_with("Opened Chrome."));
        assert_eq!(start.answer("open_app", &json!({ "name": "Chrome" })), None, "asked for once more, done once more");
        // A search on a site is not the site.
        start.next_sentence();
        assert!(start.begin(&("open_url".into(), json!({ "url": "https://www.youtube.com/" }))));
        start.finished(true, "Opened youtube.com.");
        assert_eq!(start.answer("open_url", &json!({ "url": "https://youtube.com/results?q=cats" })), None);
        assert!(start.answer("open_url", &json!({ "url": "https://youtube.com" })).is_some());
    }
}
