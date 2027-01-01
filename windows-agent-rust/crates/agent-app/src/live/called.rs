//! "Hey SayDesk", heard by the small speech model on this PC. Nothing
//! leaves the PC before the name was said, and nothing is kept.
//!
//! The model never met the name. From a Bangla speaker it writes "Hey,
//! side desk", "He said desk", "Heise Desk" or "A.C.D.SK". The vowels
//! change every time, the consonants do not: h-s-d-s-k. So those are
//! compared, and not the letters.

use std::cell::RefCell;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::ear::Ear;

const SECOND: usize = 16_000;
/// The name comes first, so this much sound is enough to look for it.
const FIRST_LOOK: usize = SECOND * 26 / 10;
/// So much quiet after the first words.
const PAUSE_MS: u128 = 400;
/// After the name a command follows, and that one has pauses in it.
const PAUSE_IN_COMMAND_MS: u128 = 900;
/// The name may come right after other talk, or after a voice on TV.
const BREATH_MS: u128 = 300;
/// The soft beginning of the next word.
const BEFORE: usize = SECOND * 3 / 10;
/// Nobody says more than this in one breath to a PC.
const LONGEST: usize = SECOND * 12;

/// Who reads the sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// The small quick model, which knows English best.
    Plain,
    /// The same one, told the name. It rather writes "SayDesk" then, but
    /// also where somebody said something else.
    Told,
    /// The model for Bangla, if it is on this PC. Slower, and it writes
    /// "হেই সে ডেস্ক" where the other one writes "Here it is".
    Bangla,
}

/// Turns sound into words.
pub type Reader = Arc<dyn Fn(Vec<i16>, Ask) -> Option<String> + Send + Sync>;

/// The Bangla model is asked no more often: a TV would keep it busy.
const SECOND_EAR_REST: Duration = Duration::from_secs(4);

/// Somebody called.
#[derive(Debug, Default, PartialEq)]
pub struct Call {
    /// What the small model wrote after the name. It knows English only,
    /// so this says that there was more, not what it was.
    pub rest: String,
    /// The same as sound, with the name. For the one who understands it.
    pub sound: Vec<i16>,
}

#[derive(Debug, PartialEq)]
enum Now {
    /// Waiting for a voice.
    Quiet,
    /// Somebody talks; the name was not looked for yet.
    New,
    /// The name was said and the sentence goes on.
    Named(String),
    /// Not for us: wait until they take a breath.
    NotUs,
    /// They took one; the next word may be the name.
    Breath,
}

/// Hears sound and tells when somebody called.
pub struct Called {
    ear: Ear,
    sound: Vec<i16>,
    now: Now,
    reader: Reader,
    /// SayDesk is switched off: only "SayDesk on" counts, not the name.
    off: bool,
    /// The user teaches it: whatever is said is the name.
    learning: bool,
    /// When the Bangla model was asked, and what it wrote.
    second_ear: RefCell<Option<(Instant, String)>>,
    /// What was read last, and whether it was the name.
    pub last: Option<(String, bool)>,
}

impl Called {
    pub fn new(reader: Reader) -> Self {
        Self { ear: Ear::new(), sound: Vec::new(), now: Now::Quiet, reader, off: false, learning: false, second_ear: RefCell::new(None), last: None }
    }

    /// For the time SayDesk is switched off.
    pub fn while_off(reader: Reader) -> Self {
        Self { off: true, ..Self::new(reader) }
    }

    /// Every short utterance comes back, with the words the model wrote.
    pub fn learning(reader: Reader) -> Self {
        Self { learning: true, ..Self::new(reader) }
    }

    /// `Some` = called.
    pub fn hear(&mut self, pcm: &[i16]) -> Option<Call> {
        let heard = self.ear.hear(pcm);
        if heard.began {
            self.sound.clear();
            self.now = Now::New;
        }
        if self.now == Now::NotUs && self.ear.quiet_for().as_millis() >= BREATH_MS {
            self.sound.clear();
            self.now = Now::Breath;
        }
        if matches!(self.now, Now::New | Now::Named(_) | Now::Breath) {
            self.sound.extend_from_slice(&heard.send);
        }
        if self.now == Now::Breath {
            self.sound.drain(..self.sound.len().saturating_sub(BEFORE));
            if self.ear.open() && self.ear.quiet_for().is_zero() {
                self.now = Now::New;
            }
        }
        let pause = if matches!(self.now, Now::Named(_)) { PAUSE_IN_COMMAND_MS } else { PAUSE_MS };
        let over = heard.ended || self.ear.quiet_for().as_millis() >= pause || self.sound.len() >= LONGEST;
        // "SayDesk on" is short and only whole does it mean anything.
        let first_look = !self.off && !self.learning && self.sound.len() >= FIRST_LOOK;
        if self.now == Now::New && (over || first_look) {
            match self.read() {
                // Only the name was said: the command comes now.
                Some(rest) if over && rest.is_empty() => return self.call(rest),
                // It goes on, perhaps after a short pause.
                Some(rest) if !heard.ended && self.sound.len() < LONGEST => self.now = Now::Named(rest),
                Some(rest) => return self.call(rest),
                None => self.now = Now::NotUs,
            }
        } else if let (Now::Named(rest), true) = (&self.now, over) {
            // The first look may have ended in the middle of the name's
            // sentence; that more came is known by now.
            let rest = if rest.is_empty() { "…".to_string() } else { rest.clone() };
            return self.call(rest);
        }
        if heard.ended {
            self.now = Now::Quiet;
            self.sound.clear();
        }
        None
    }

    fn call(&mut self, rest: String) -> Option<Call> {
        self.now = Now::NotUs;
        Some(Call { rest, sound: std::mem::take(&mut self.sound) })
    }

    fn read(&mut self) -> Option<String> {
        let plain = (self.reader)(self.sound.clone(), Ask::Plain)?;
        if self.learning {
            // A cough or a whole sentence is not the name.
            return (3..=8).contains(&bones(&plain).len()).then_some(plain);
        }
        let before = self.second_ear.borrow().as_ref().map(|s| s.0);
        let found = self.look(&plain);
        let second = self.second_ear.borrow().clone().filter(|s| Some(s.0) != before);
        self.last = Some((second.map_or(plain, |s| s.1), found.is_some()));
        found
    }

    fn look(&self, plain: &str) -> Option<String> {
        use agent_core::phrases::power;
        let told = || (self.reader)(self.sound.clone(), Ask::Told);
        let found = name_in(plain);
        if self.off {
            let on = power(plain) == Some(true)
                || found != Found::No && told().is_some_and(|said| power(&said) == Some(true));
            return on.then(String::new);
        }
        // "SayDesk stop" needs no greeting.
        if power(plain) == Some(false) {
            return Some(plain.to_string());
        }
        match found {
            Found::Yes(rest) => Some(rest),
            Found::No => self.in_bangla(plain),
            // Not sure. Told the name, the model hears better, but it
            // must have been close without that.
            Found::Perhaps => {
                let said = told()?;
                if power(&said) == Some(false) { Some(said) } else { after_name(&said).or_else(|| self.in_bangla(plain)) }
            }
        }
    }

    /// Something began like a greeting. What the quick model made of the
    /// rest says little when a Bangla speaker talks.
    fn in_bangla(&self, plain: &str) -> Option<String> {
        if !greets(plain) || self.second_ear.borrow().as_ref().is_some_and(|(at, _)| at.elapsed() < SECOND_EAR_REST) {
            return None;
        }
        let said = (self.reader)(self.sound.clone(), Ask::Bangla)?;
        *self.second_ear.borrow_mut() = Some((Instant::now(), said.clone()));
        after_name(&said).or_else(|| nearly(&said))
    }
}

#[derive(Debug, PartialEq)]
enum Found {
    /// With what follows.
    Yes(String),
    Perhaps,
    No,
}

/// What the name sounds like without its vowels.
const NAME: &str = "sdsk";
const GREETED: &str = "hsdsk";
const GREETINGS: [&str; 17] =
    ["hey", "hay", "hi", "he", "hello", "ok", "okay", "a", "ay", "yo", "hej", "hei", "হে", "এই", "হেই", "হ্যালো", "ওকে"];
/// "His desk is clean" has the same consonants.
const OTHER_WORDS: [&str; 9] = ["his", "has", "is", "as", "us", "this", "that's", "it's", "use"];

/// How this user says it, as the model writes it down. Learned with
/// "Teach it my voice".
static LEARNED: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn set_learned(bones: Vec<String>) {
    *LEARNED.lock().unwrap_or_else(|e| e.into_inner()) = bones;
}

/// Is this some way of writing the name, or only noise and other words?
/// What was learned wakes SayDesk every time, so nonsense stays out.
pub fn worth_learning(bones: &str) -> bool {
    (4..=9).contains(&bones.len()) && letters_off(bones.trim_start_matches('h'), NAME) <= 2
}

/// The consonants that are heard, each once: "Hey, side desk" = "hsdsk".
pub fn bones(said: &str) -> String {
    let mut out = String::new();
    let letters: Vec<char> = said.to_lowercase().chars().collect();
    for (i, c) in letters.iter().enumerate() {
        let next = letters.get(i + 1).copied().unwrap_or(' ');
        let first = i == 0 || !letters[i - 1].is_alphanumeric();
        // A letter that stands alone is said by its name: "A.C.D.SK".
        let alone = first && !next.is_alphanumeric();
        let bone = match c {
            'h' | 'হ' if first => 'h',
            // A Bangla speaker's z is written with জ.
            's' | 'z' | 'স' | 'শ' | 'ষ' | 'ছ' | 'জ' => 's',
            'c' if alone || matches!(next, 'e' | 'i' | 'y' | 'h') => 's',
            'x' => {
                if !out.ends_with('k') { out.push('k'); }
                's'
            }
            'd' | 'ড' | 'দ' => 'd',
            't' if next == 'h' => 'd',
            't' | 'ট' | 'ত' => 't',
            'c' | 'k' | 'q' | 'ক' => 'k',
            'b' | 'p' | 'f' | 'v' | 'm' | 'w' | 'ব' | 'প' | 'ফ' | 'ম' => 'b',
            'g' | 'j' | 'গ' | 'খ' => 'g',
            'l' | 'r' | 'n' | 'ল' | 'র' | 'ন' => 'l',
            _ => continue,
        };
        if !out.ends_with(bone) {
            out.push(bone);
        }
    }
    out
}

fn bare(word: &str) -> String {
    word.chars().filter(|c| !",.!?।\"".contains(*c)).collect::<String>().to_lowercase()
}

fn greets(said: &str) -> bool {
    let first = said.split_whitespace().next().map(bare).unwrap_or_default();
    GREETINGS.contains(&first.as_str()) || bones(said).starts_with('h')
}

/// "the desk" is a thing, not a name.
fn a_thing(words: &[&str]) -> bool {
    const BEFORE: [&str; 14] = ["the", "this", "that", "my", "your", "his", "her", "our", "help", "front", "দ্য", "দি", "এই", "আমার"];
    matches!(words, [.., before, last] if words.len() > 2 && BEFORE.contains(&bare(before).as_str()) && bones(last).starts_with("dsk"))
}

/// The Bangla model wrote "হেস রেস্ক" or "হেই স্যার ডেস্ক": one letter off.
fn nearly(said: &str) -> Option<String> {
    let words: Vec<&str> = said.split_whitespace().collect();
    (1..=words.len().min(4)).find_map(|length| {
        let whole = bones(&words[..length].join(" "));
        let close = greets(said) && whole.len() >= 4 && whole.ends_with("sk") && !a_thing(&words[..length])
            && letters_off(whole.trim_start_matches('h'), NAME) <= 1;
        close.then(|| words[length..].join(" "))
    })
}

/// Does the sentence begin with the name?
fn name_in(said: &str) -> Found {
    let words: Vec<&str> = said.split_whitespace().collect();
    let Some(first) = words.first().map(|w| bare(w)) else { return Found::No };
    let greeted = words.len() > 1 && GREETINGS.contains(&first.as_str());
    let learned = LEARNED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for length in 1..=words.len().min(5) {
        let whole = bones(&words[..length].join(" "));
        let rest = || words[length..].join(" ");
        if learned.iter().any(|l| *l == whole) {
            return Found::Yes(rest());
        }
        let after = if greeted { bones(&words[1..length].join(" ")) } else { whole.clone() };
        if after != NAME && whole != GREETED {
            continue;
        }
        if a_thing(&words[..length]) {
            return Found::No;
        }
        // "He has a desk" too. "He's a desk" is how the name comes out.
        let second = words.get(1).map(|w| bare(w)).unwrap_or_default();
        if OTHER_WORDS.contains(&first.as_str()) || (greeted && OTHER_WORDS.contains(&second.as_str())) {
            return Found::Perhaps;
        }
        if greeted || whole == GREETED {
            return Found::Yes(rest());
        }
        // "SayDesk, open Chrome" is said to it; "SayDesk is nice" is not.
        let spoken_to = words[length - 1].ends_with([',', '!', '.', '?', '।']);
        let named = first.starts_with(['s', 'স']);
        return if named && (rest().is_empty() || spoken_to) { Found::Yes(rest()) } else { Found::Perhaps };
    }
    // Close to it in the first words?
    let start = bones(&words[..words.len().min(4)].join(" "));
    let start = start.trim_start_matches(['h', 'k']);
    let near = (3..=5).any(|n| start.get(..n.min(start.len())).is_some_and(|part| letters_off(part, NAME) <= 1));
    if near { Found::Perhaps } else { Found::No }
}

/// How many letters must be changed, added or left out.
fn letters_off(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut corner = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let next = (corner + (x != *y) as usize).min(row[j] + 1).min(row[j + 1] + 1);
            corner = std::mem::replace(&mut row[j + 1], next);
        }
    }
    row[b.len()]
}

/// What follows "Hey SayDesk" at the start of a sentence, or `None` when
/// the sentence does not begin with it. The name alone counts too, but
/// "SayDesk is nice" is talk about it, not to it.
pub fn after_name(said: &str) -> Option<String> {
    match name_in(said) {
        Found::Yes(rest) => Some(rest),
        _ => None,
    }
}

/// The command without the name, or all of it when the name is not seen.
pub fn without_name(said: &str) -> String {
    after_name(said).unwrap_or_else(|| said.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_is_known_however_the_model_writes_it() {
        // Word for word what the small model wrote for Bangla speakers.
        for said in ["Hey, side desk.", "Hey, say desk.", "Hey, say Desk.", "He's a desk.", "A.C.D.SK", "A sedesque", "HeySayDesk",
                     "Hay Saydisk", "Okay, said desk.", "SayDesk?", "Hey Shay Desk.", "Hey sadisk", "Hi SayDesk!", "হেই সেডেস্ক।", "এই সে ডেস্ক",
                     "হে সাইড ডেস্ক!", "হ্যালো সেডেস্ক"] {
            let found = name_in(said);
            assert!(matches!(&found, Found::Yes(rest) if rest.is_empty()) || said.starts_with("A.C") || said == "A sedesque", "{said}: {found:?}");
            assert_ne!(found, Found::No, "{said}");
        }
        for (said, rest) in [("He said desk. Open chrome.", "Open chrome."), ("Heise Desk Gromkolo", "Gromkolo"),
                             ("Hey say Desk, you too be a Tagan Chalau.", "you too be a Tagan Chalau."),
                             ("হেই সেডেস্ক, ক্রোম খোলো।", "ক্রোম খোলো।"), ("SayDesk, open Chrome", "open Chrome")] {
            assert_eq!(after_name(said).as_deref(), Some(rest), "{said}");
        }
        for said in ["", "Hey", "SayDesk is a nice program.", "I use SayDesk every day", "Hey, save this to the desk", "Hey, say that again",
                     "Hey, save disk space", "Hey Siri", "okay the desk is clean", "He sits at his desk", "Hey, say this", "Hi, sad to ask",
                     "The computer assistant called SayDesk.", "His desk is clean.", "I said this desk is big", "সে ডাক্তারের কাছে গেছে",
                     "He said the desk is too small.", "He has a desk job in the city.", "Hey, is the help desk open?", "হি সেড দ্য ডেস্ক ইজ টু স্মল", "এই শোনো, দেশে কী খবর", "সাদিক ভাই কেমন আছেন", "He has a daughter"] {
            assert_eq!(after_name(said), None, "{said}");
        }
    }

    #[test]
    fn what_was_taught_counts_too() {
        for said in ["Hey, side desk.", "A sedesque.", "He's a desk.", "Hsidesk", "A.C.D.SK"] {
            assert!(worth_learning(&bones(said)), "{said} {}", bones(said));
        }
        for said in ["Thank you.", "Yes", "Hello", "I am going to the market now", "Okay", "What time is it?"] {
            assert!(!worth_learning(&bones(said)), "{said} {}", bones(said));
        }
        assert_eq!(after_name("Hey, Sheldon disc. Open it"), None);
        set_learned(vec![bones("Hey, Sheldon disc.")]);
        assert_eq!(after_name("Hey, Sheldon disc. Open it").as_deref(), Some("Open it"));
        set_learned(Vec::new());
    }

    fn voice(tenths: usize) -> Vec<i16> {
        super::super::ear::voice_like(tenths * 100)
    }

    fn quiet(tenths: usize) -> Vec<i16> {
        vec![0i16; 1_600 * tenths]
    }

    /// Feed sound the way a microphone does.
    fn feed(called: &mut Called, sound: &[i16]) -> Option<Call> {
        sound.chunks(160).find_map(|piece| called.hear(piece))
    }

    /// Answers in this order, and counts how often it was asked.
    fn writes(answers: &[&'static str]) -> (Reader, Arc<Mutex<Vec<&'static str>>>) {
        let left = Arc::new(Mutex::new(answers.iter().rev().copied().collect::<Vec<_>>()));
        let take = left.clone();
        (Arc::new(move |_, ask| if ask == Ask::Bangla { None } else { take.lock().unwrap().pop().map(str::to_string) }), left)
    }

    #[test]
    fn off_and_on_are_heard_without_a_greeting() {
        let hear = |said: &'static str, off: bool| {
            let reader: Reader = Arc::new(move |_, _| Some(said.to_string()));
            let mut called = if off { Called::while_off(reader) } else { Called::new(reader) };
            feed(&mut called, &[quiet(15), voice(12), quiet(15)].concat()).map(|c| c.rest)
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
    fn a_call_brings_the_sound_of_the_whole_sentence() {
        // A quiet room is not read, and the name alone is one look.
        let (reader, left) = writes(&["Hey say desk."]);
        let mut called = Called::new(reader);
        assert_eq!(feed(&mut called, &quiet(15)), None);
        assert_eq!(left.lock().unwrap().len(), 1);
        assert_eq!(feed(&mut called, &[voice(8), quiet(15)].concat()).unwrap().rest, "");

        // A pause in the command does not end it: both parts are there.
        let (reader, _) = writes(&["Hey say desk, chrome"]);
        let mut called = Called::new(reader);
        let call = feed(&mut called, &[quiet(5), voice(30), quiet(6), voice(20), quiet(15)].concat()).unwrap();
        assert!(!call.rest.is_empty() && call.sound.len() > 1_600 * 52, "{}", call.sound.len());

        // Long talk between people is read once, not again and again.
        let (reader, left) = writes(&["what a day today", "never asked"]);
        assert_eq!(feed(&mut Called::new(reader), &[quiet(15), voice(90), quiet(15)].concat()), None);
        assert_eq!(left.lock().unwrap().len(), 1);

        // After a breath in other talk the name is looked for again.
        let (reader, _) = writes(&["and so on", "Hey SayDesk."]);
        let talk = [quiet(15), voice(30), quiet(4), voice(8), quiet(8)].concat();
        assert_eq!(feed(&mut Called::new(reader), &talk).unwrap().rest, "");
    }

    #[test]
    fn the_bangla_model_hears_what_the_other_one_missed() {
        let hear = |plain: &'static str, bangla: &'static str| {
            let asked = Arc::new(Mutex::new(0));
            let count = asked.clone();
            let reader: Reader = Arc::new(move |_, ask| match ask {
                Ask::Plain | Ask::Told => Some(plain.to_string()),
                Ask::Bangla => { *count.lock().unwrap() += 1; Some(bangla.to_string()) }
            });
            let mut called = Called::new(reader);
            let call = feed(&mut called, &[quiet(5), voice(12), quiet(15), voice(12), quiet(15)].concat());
            let times = *asked.lock().unwrap();
            (call.map(|c| c.rest), times)
        };
        // Both columns word for word from recordings.
        for (plain, bangla, rest) in [("Here it is", "হেজ রিস্ক", ""), ("Hey Siri desk", "হেই সিরিডাস্ক", ""),
                                      ("Hs. H", "হে সেই ডেস্ক শুনছ", "শুনছ"), ("Hey sir", "হেই স্যার ডেস্ক", "")] {
            assert_eq!(hear(plain, bangla), (Some(rest.to_string()), 1), "{plain}");
        }
        assert_eq!(hear("Hello there", "হ্যালো কেমন আছেন"), (None, 1), "asked once, then it rests");
        assert_eq!(hear("Today I will cut it", "হেই সে ডেস্ক"), (None, 0), "no greeting, so nobody asks");
        assert_eq!(hear("He said the desk is small", "হি সেড দ্য ডেস্ক ইজ স্মল").0, None);
    }

    #[test]
    fn teaching_gives_back_what_was_written() {
        let (reader, _) = writes(&["ah", "Hey, sell a desk"]);
        let mut called = Called::learning(reader);
        let call = feed(&mut called, &[quiet(5), voice(8), quiet(15), voice(9), quiet(15)].concat()).unwrap();
        assert_eq!(call.rest, "Hey, sell a desk");
    }
}
