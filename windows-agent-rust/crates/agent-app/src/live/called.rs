//! "Hey SayDesk", heard by the small speech model on this PC. Nothing
//! leaves the PC before the name was said, and nothing is kept.

use super::ahead::Listener;
use super::ear::Ear;

const SECOND: usize = 16_000;
/// The name comes first, so this much sound is enough to look for it.
const FIRST_LOOK: usize = SECOND * 2;
/// So much quiet after the last word.
const PAUSE_MS: u128 = 500;
/// Nobody says more than this in one breath to a PC.
const LONGEST: usize = SECOND * 12;

#[derive(Debug, PartialEq)]
enum Now {
    /// Waiting for a voice.
    Quiet,
    /// Somebody talks; the name was not looked for yet.
    New,
    /// The name was said and the sentence goes on.
    Named,
    /// Not for us: wait until they stop.
    NotUs,
}

/// Hears sound and tells when somebody called.
pub struct Called {
    ear: Ear,
    sound: Vec<i16>,
    now: Now,
    listener: Listener,
    /// SayDesk is switched off: only "SayDesk on" counts, not the name.
    off: bool,
}

impl Called {
    pub fn new(listener: Listener) -> Self {
        Self { ear: Ear::new(), sound: Vec::new(), now: Now::Quiet, listener, off: false }
    }

    /// For the time SayDesk is switched off.
    pub fn while_off(listener: Listener) -> Self {
        Self { off: true, ..Self::new(listener) }
    }

    /// `Some` = called, with what was said after the name (often nothing).
    pub fn hear(&mut self, pcm: &[i16]) -> Option<String> {
        let heard = self.ear.hear(pcm);
        if heard.began {
            self.sound.clear();
            self.now = Now::New;
        }
        if matches!(self.now, Now::New | Now::Named) {
            self.sound.extend_from_slice(&heard.send);
        }
        let paused = heard.ended || self.ear.quiet_for().as_millis() >= PAUSE_MS;
        let over = paused || self.sound.len() >= LONGEST;
        // "SayDesk on" is short and only whole does it mean anything.
        let first_look = !self.off && self.sound.len() >= FIRST_LOOK;
        if self.now == Now::New && (over || first_look) {
            match self.read() {
                Some(rest) if over => return Some(rest),
                Some(_) => self.now = Now::Named,
                None => self.now = Now::NotUs,
            }
        } else if self.now == Now::Named && over {
            // The whole sentence says it better than its first part, but
            // called is called.
            return Some(self.read().unwrap_or_default());
        }
        if heard.ended {
            self.now = Now::Quiet;
            self.sound.clear();
        }
        None
    }

    fn read(&self) -> Option<String> {
        let said = (self.listener)(self.sound.clone())?;
        match agent_core::phrases::power(&said) {
            Some(true) if self.off => Some(String::new()),
            _ if self.off => None,
            // "SayDesk stop" needs no greeting.
            Some(false) => Some(said),
            _ => after_name(&said),
        }
    }
}

/// Written the way the small model hears the name.
const NAMES: [&str; 6] = ["saydesk", "saiddesk", "sayddesk", "saysdesk", "sedesk", "সেডেস্ক"];
const GREETINGS: [&str; 14] =
    ["hey", "hay", "hi", "he", "hello", "ok", "okay", "a", "ay", "yo", "hej", "হে", "এই", "হেই"];

/// What follows "Hey SayDesk" at the start of a sentence, or `None` when
/// the sentence does not begin with it. The name alone counts too, but
/// "SayDesk is nice" is talk about it, not to it.
pub fn after_name(said: &str) -> Option<String> {
    let words: Vec<&str> = said.split_whitespace().collect();
    let plain: Vec<String> =
        words.iter().map(|w| w.chars().filter(|c| !c.is_ascii_punctuation() && *c != '।').collect::<String>().to_lowercase()).collect();
    let greeted = plain.first().is_some_and(|w| GREETINGS.contains(&w.as_str()));
    let start = greeted as usize;
    for length in [2, 1, 3] {
        let Some(part) = plain.get(start..start + length) else { continue };
        let joined = part.concat();
        let (greeted, name) = match joined.strip_prefix("hey") {
            Some(rest) if !greeted => (true, rest),
            _ => (greeted, joined.as_str()),
        };
        if !NAMES.iter().any(|n| one_letter_off(n, name)) {
            continue;
        }
        let rest = words[start + length..].join(" ");
        return (greeted || rest.is_empty()).then_some(rest);
    }
    None
}

/// The same word, or with one letter changed, missing or too many.
fn one_letter_off(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[same..], &b[same..]);
    match (a.len(), b.len()) {
        (0, 0) => true,
        (x, y) if x == y => a[1..] == b[1..],
        (x, y) if x == y + 1 => a[1..] == *b,
        (x, y) if x + 1 == y => *a == b[1..],
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn the_name_is_known_however_it_is_written_down() {
        let rest = |said: &str| after_name(said);
        for said in ["Hey SayDesk.", "Hey, Say Desk!", "hey say desk", "Hay Saydisk", "Okay, said desk.", "HeySayDesk", "SayDesk?", "হেই সেডেস্ক।"] {
            assert_eq!(rest(said).as_deref(), Some(""), "{said}");
        }
        assert_eq!(rest("Hey SayDesk, open Notepad.").as_deref(), Some("open Notepad."));
        assert_eq!(rest("Hey say desk volume 50").as_deref(), Some("volume 50"));
        for said in ["", "Hey", "SayDesk is a nice program.", "I use SayDesk every day", "Hey, save this to the desk",
                     "Hey, say that again", "Hey, save disk space", "Hey Siri", "okay the desk is clean"] {
            assert_eq!(rest(said), None, "{said}");
        }
    }

    fn voice(tenths: usize) -> Vec<i16> {
        (0..tenths * 1_600).map(|i| if i % 40 < 20 { 6_000 } else { -6_000 }).collect()
    }

    /// Feed sound the way a microphone does.
    fn feed(called: &mut Called, sound: &[i16]) -> Option<String> {
        sound.chunks(160).find_map(|piece| called.hear(piece))
    }

    #[test]
    fn off_and_on_are_heard_without_a_greeting() {
        let hear = |said: &'static str, off: bool| {
            let listener: Listener = Arc::new(move |_| Some(said.to_string()));
            let mut called = if off { Called::while_off(listener) } else { Called::new(listener) };
            feed(&mut called, &[vec![0i16; 1_600 * 15], voice(12), vec![0i16; 1_600 * 15]].concat())
        };
        for said in ["SayDesk on.", "Open SayDesk", "Start Say Desk.", "SayDesk চালু হও।"] {
            assert_eq!(hear(said, true).as_deref(), Some(""), "{said}");
        }
        // Switched off it stays off for everything else.
        for said in ["Hey SayDesk", "Hey SayDesk, open Notepad", "SayDesk stop", "open the window", "start"] {
            assert_eq!(hear(said, true), None, "{said}");
        }
        assert_eq!(hear("SayDesk stop.", false).as_deref(), Some("SayDesk stop."));
        assert_eq!(hear("stop the music", false), None);
    }

    #[test]
    fn only_a_sentence_with_the_name_wakes_it() {
        let answers = Arc::new(Mutex::new(vec!["Hey SayDesk, open Notepad.", "Hey SayDesk, open", "what a day today", "Hey SayDesk."]));
        let (left, quiet) = (answers.clone(), vec![0i16; 1_600 * 15]);
        let mut called = Called::new(Arc::new(move |_| left.lock().unwrap().pop().map(str::to_string)));
        assert_eq!(feed(&mut called, &quiet), None);
        assert_eq!(answers.lock().unwrap().len(), 4, "a quiet room is not read");
        // Only the name.
        assert_eq!(feed(&mut called, &[voice(8), quiet.clone()].concat()).as_deref(), Some(""));

        let left = answers.clone();
        let mut called = Called::new(Arc::new(move |_| left.lock().unwrap().pop().map(str::to_string)));
        // Long talk between people is read once, not again and again.
        assert_eq!(feed(&mut called, &[quiet.clone(), voice(90), quiet.clone()].concat()), None);
        assert_eq!(answers.lock().unwrap().len(), 2);
        // The name and then a job: read again when the sentence is over.
        assert_eq!(feed(&mut called, &[voice(30), quiet].concat()).as_deref(), Some("open Notepad."));
    }
}
