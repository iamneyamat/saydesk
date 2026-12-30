//! What people read, in Bangla.
//!
//! Inside the program every message is English: the AI, the log and the
//! tests read the same words. Only on the way to a person (the window,
//! the phone) a message goes through [`say`]. The Bangla is in
//! `words_bn.txt`, one message on a line:
//!
//! ```text
//! Opened {}. => {} খুলেছি।
//! Timer set for {}. => {1!}-এর timer দিয়েছি।
//! ```
//!
//! `{}` stands for a name or a number and goes over as it is. `{1}`
//! picks one by its place, and `{1!}` puts it into Bangla too ("10
//! minutes"). A message that is not in the list stays English.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use serde_json::Value;

const LIST: &str = include_str!("words_bn.txt");
/// A window asks for the same few lines again and again.
const REMEMBERED: usize = 400;
/// Longer text is an answer of the AI or a picture, never one of ours.
const LONGEST: usize = 2_000;

struct Entry {
    /// The fixed pieces around the `{}`.
    pieces: Vec<&'static str>,
    bangla: &'static str,
}

struct List {
    whole: HashMap<&'static str, &'static str>,
    /// The most fixed letters first: the closest fit wins.
    with_gaps: Vec<Entry>,
}

fn list() -> &'static List {
    static READ: OnceLock<List> = OnceLock::new();
    READ.get_or_init(|| {
        let mut whole = HashMap::new();
        let mut with_gaps = Vec::new();
        for (english, bangla) in lines() {
            if english.contains("{}") {
                with_gaps.push(Entry { pieces: english.split("{}").collect(), bangla });
            } else {
                whole.insert(english, bangla);
            }
        }
        with_gaps.sort_by_key(|e| std::cmp::Reverse(e.pieces.iter().map(|p| p.len()).sum::<usize>()));
        List { whole, with_gaps }
    })
}

fn lines() -> impl Iterator<Item = (&'static str, &'static str)> {
    LIST.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| l.split_once(" => "))
}

/// The message in the language of the reader.
pub fn say(message: &str, bangla: bool) -> String {
    static KNOWN: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    if !bangla || message.is_empty() || message.len() > LONGEST {
        return message.to_string();
    }
    let known = KNOWN.get_or_init(Default::default);
    if let Some(said) = known.lock().unwrap_or_else(|e| e.into_inner()).get(message) {
        return said.clone();
    }
    let said = parts(message);
    let mut known = known.lock().unwrap_or_else(|e| e.into_inner());
    if known.len() >= REMEMBERED {
        known.clear();
    }
    known.insert(message.to_string(), said.clone());
    said
}

/// A message can be several of ours put together.
fn parts(message: &str) -> String {
    if let Some(said) = list().whole.get(message) {
        return said.to_string();
    }
    for between in ["\n", "  \u{b7}  ", " \u{b7} ", " \u{2022} "] {
        if message.contains(between) {
            return message.split(between).map(parts).collect::<Vec<_>>().join(between);
        }
    }
    if let Some(said) = one(message) {
        return said;
    }
    // Sentence by sentence, the longest run that is in the list first.
    let ends: Vec<usize> = message
        .match_indices(' ')
        .map(|(at, _)| at)
        .filter(|at| message[..*at].ends_with(['.', '?', '!', '\u{2026}']))
        .collect();
    for at in ends.iter().rev() {
        if let Some(said) = one(&message[..*at]) {
            return format!("{said} {}", parts(&message[at + 1..]));
        }
    }
    match ends.first() {
        Some(at) => format!("{} {}", &message[..*at], parts(&message[at + 1..])),
        None => message.to_string(),
    }
}

fn one(message: &str) -> Option<String> {
    let list = list();
    if let Some(said) = list.whole.get(message) {
        return Some(said.to_string());
    }
    list.with_gaps
        .iter()
        .find_map(|e| gaps(&e.pieces, message).map(|found| fill(e.bangla, &found)))
        .or_else(|| amount(message))
}

/// What stands in the gaps, when the fixed pieces fit.
fn gaps<'a>(pieces: &[&str], message: &'a str) -> Option<Vec<&'a str>> {
    let (last, first_ones) = pieces.split_last()?;
    let (first, middle) = first_ones.split_first()?;
    let mut rest = message.strip_prefix(first)?;
    let mut found = Vec::with_capacity(pieces.len());
    for piece in middle {
        let at = rest.find(piece)?;
        found.push(&rest[..at]);
        rest = &rest[at + piece.len()..];
    }
    found.push(rest.strip_suffix(last)?);
    found.iter().all(|f| !f.is_empty()).then_some(found)
}

fn fill(bangla: &str, found: &[&str]) -> String {
    let mut out = String::with_capacity(bangla.len() + 32);
    let mut next = 0;
    let mut rest = bangla;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}').map(|c| c + open) else { break };
        out.push_str(&rest[..open]);
        let (number, translate) = match rest[open + 1..close].strip_suffix('!') {
            Some(number) => (number, true),
            None => (&rest[open + 1..close], false),
        };
        let place = match number.parse::<usize>() {
            Ok(n) => n - 1,
            Err(_) => next,
        };
        next = place + 1;
        let word = found.get(place).copied().unwrap_or_default();
        if translate {
            out.push_str(&parts(word));
        } else {
            out.push_str(word);
        }
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    out
}

/// "1 hour 5 minutes", "42 s": numbers with a unit and nothing else.
fn amount(message: &str) -> Option<String> {
    let mut out: Vec<String> = Vec::new();
    let mut units = 0;
    for word in message.split(' ') {
        let bare = word.trim_end_matches([',', '.']);
        let unit = match bare {
            "day" | "days" => "দিন",
            "hour" | "hours" | "h" => "ঘণ্টা",
            "minute" | "minutes" | "min" => "মিনিট",
            "second" | "seconds" | "sec" | "s" => "সেকেন্ড",
            "step" | "steps" => "ধাপ",
            "letter" | "letters" => "অক্ষর",
            number if number.parse::<f64>().is_ok() => {
                out.push(number.to_string());
                continue;
            }
            _ => return None,
        };
        units += 1;
        out.push(unit.to_string());
    }
    (units > 0 && out.len() == units * 2).then(|| out.join(" "))
}

/// The parts of a message to the phone that a person reads.
const READ_BY_PEOPLE: &[&str] = &["message", "question", "reason", "yes"];
/// These carry the person's own words.
const THEIR_OWN: &[&str] = &["command", "clipboard", "voice_transcript", "file_offer", "settings"];

/// One text frame on its way to a phone set to Bangla.
pub fn for_phone(frame: String) -> String {
    // Pictures are long and have nothing to read in them.
    if frame.len() > 64 * 1024 || !READ_BY_PEOPLE.iter().any(|k| frame.contains(k)) {
        return frame;
    }
    let Ok(Value::Object(mut fields)) = serde_json::from_str::<Value>(&frame) else {
        return frame;
    };
    if fields.get("type").and_then(Value::as_str).is_some_and(|t| THEIR_OWN.contains(&t)) {
        return frame;
    }
    for key in READ_BY_PEOPLE {
        if let Some(Value::String(text)) = fields.get_mut(*key) {
            *text = say(text, true);
        }
    }
    Value::Object(fields).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bn(text: &str) -> String {
        say(text, true)
    }

    #[test]
    fn english_stays_as_it_is_for_an_english_reader() {
        assert_eq!(say("Folder opened: Downloads", false), "Folder opened: Downloads");
    }

    #[test]
    fn names_and_numbers_go_over_untouched() {
        assert_eq!(bn("Opened Notepad."), "Notepad খুলেছি।");
        assert_eq!(bn("Volume set to 30%."), "Volume 30% করেছি।");
    }

    #[test]
    fn lengths_of_time_are_put_into_bangla() {
        assert_eq!(bn("Timer set for 1 hour 5 minutes."), "Timer দিয়েছি, 1 ঘণ্টা 5 মিনিট পর বাজবে।");
        assert_eq!(bn("42 s"), "42 সেকেন্ড");
        assert_eq!(bn("5 apples"), "5 apples");
        assert_eq!(
            bn("Today 14:05  \u{b7}  42 s  \u{b7}  6 steps"),
            "আজকে 14:05  \u{b7}  42 সেকেন্ড  \u{b7}  6 ধাপ"
        );
        // The line of a running job.
        assert_eq!(
            bn("Step 3 of 30 \u{b7} Paused \u{b7} 1.2 s"),
            "30 ধাপের 3 নম্বর \u{b7} থেমে আছে \u{b7} 1.2 সেকেন্ড"
        );
    }

    #[test]
    fn several_messages_in_one_are_all_translated() {
        let said = bn("Battery 80%, charging. Memory: 3.1 GB free of 15.8 GB.");
        assert!(!said.contains("charging") && !said.contains("free"), "{said}");
        assert!(said.contains("80%") && said.contains("15.8 GB"), "{said}");
    }

    #[test]
    fn words_of_the_ai_stay_when_they_are_not_ours() {
        assert_eq!(bn("The invoice is in the third folder."), "The invoice is in the third folder.");
    }

    #[test]
    fn a_phone_frame_changes_only_where_people_read() {
        let out = for_phone(r#"{"type":"result","id":"a","ok":false,"error":"stopped","message":"Nothing was running."}"#.into());
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["error"], "stopped");
        assert!(!v["message"].as_str().unwrap().contains("Nothing"), "{out}");
        let own = r#"{"type":"clipboard","text":"x","message":"Nothing was running."}"#.to_string();
        assert_eq!(for_phone(own.clone()), own);
    }

    #[test]
    fn the_list_is_sound() {
        let mut seen = std::collections::HashSet::new();
        let mut wrong = Vec::new();
        for (n, line) in LIST.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((english, bangla)) = line.split_once(" => ") else {
                wrong.push(format!("line {}: no arrow", n + 1));
                continue;
            };
            if !seen.insert(english) {
                wrong.push(format!("line {}: twice: {english}", n + 1));
            }
            let gaps = english.matches("{}").count();
            let used = bangla.matches('{').count();
            if used > gaps || (gaps > 0 && used == 0) {
                wrong.push(format!("line {}: gaps do not fit: {english}", n + 1));
            }
            if bangla.contains(|c: char| ('০'..='৯').contains(&c)) {
                wrong.push(format!("line {}: digits as in the rest of SayDesk, please", n + 1));
            }
            for stiff in ["রোজ", "কুড়ি", "বোতাম", "অনুগ্রহ", "ব্যর্থ", "সফলভাবে", "ত্রুটি", "সম্পন্ন", "প্রদান", "উক্ত"] {
                if bangla.contains(stiff) {
                    wrong.push(format!("line {}: nobody says {stiff}", n + 1));
                }
            }
        }
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }
}
