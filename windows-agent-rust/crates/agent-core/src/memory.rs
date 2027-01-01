//! What the user asked for before, and what usually came next. It stays
//! in one file on this PC.
//!
//! Three uses:
//! - The AI is told about the last jobs, so "write my mail again" means
//!   something, and how a similar job worked, so it need not search.
//! - When a job is over, what usually follows is offered. "Yes" does it.
//! - A way that worked twice becomes a saved routine (see `brain`).
//!
//! Mail addresses, long numbers and whatever follows the word "password"
//! are never written down.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::brain::goal_similarity;

const MOST: usize = 400;
/// "Just before" for the AI.
const LATELY: i64 = 30 * 60;
/// What comes later than this has nothing to do with the job before.
const FOLLOWS_WITHIN: i64 = 10 * 60;
/// The same wish in other words.
const ALIKE: f64 = 0.6;
/// Seen so often, it is a habit.
const HABIT: usize = 2;
/// "Yes" long after the offer means something else.
const OFFER_LASTS: Duration = Duration::from_secs(180);
const MOST_STEPS: usize = 14;
const AGAIN_WITHIN: i64 = 180;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Remembered {
    /// Seconds since 1970.
    pub at: i64,
    pub goal: String,
    pub ok: bool,
    /// "Opening canva.com", "Clicking Continue": never what was written.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub result: String,
    /// Nothing went wrong on the way, so the way is worth telling.
    pub smooth: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// The user took the offer: do this.
    Do(String),
    No,
}

#[derive(Default)]
pub struct Memory {
    file: Mutex<Option<PathBuf>>,
    jobs: Mutex<Vec<Remembered>>,
    offer: Mutex<Option<(Instant, Vec<String>)>>,
}

impl Memory {
    /// Nothing is written until the app says where.
    pub fn keep_in(&self, file: Option<PathBuf>) {
        let jobs = file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        *self.jobs.lock().unwrap() = jobs;
        *self.file.lock().unwrap() = file;
    }

    pub fn remember(&self, mut job: Remembered) {
        // "The same again, only 5 of them" needs every detail of the last one.
        job.goal = without_secrets(&job.goal, 900);
        job.result = without_secrets(&job.result, 160);
        if job.goal.is_empty() {
            return;
        }
        job.steps.truncate(MOST_STEPS);
        for step in &mut job.steps {
            *step = without_secrets(step, 90);
        }
        let mut jobs = self.jobs.lock().unwrap();
        // Asked for again at once, or a complaint: the way before was
        // not a good one, whatever its result said.
        if let Some(before) = jobs.last_mut().filter(|b| job.at - b.at <= AGAIN_WITHIN && !b.steps.is_empty()) {
            if goal_similarity(&before.goal, &job.goal) >= ALIKE || complains(&job.goal) {
                before.smooth = false;
            }
        }
        jobs.push(job);
        let extra = jobs.len().saturating_sub(MOST);
        jobs.drain(..extra);
        self.write(&jobs);
    }

    fn write(&self, jobs: &[Remembered]) {
        let Some(file) = self.file.lock().unwrap().clone() else { return };
        let Ok(text) = serde_json::to_string(jobs) else { return };
        if let Some(folder) = file.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let new = file.with_extension("json.tmp");
        if std::fs::write(&new, text).is_ok() {
            let _ = std::fs::rename(&new, &file);
        }
    }

    pub fn forget_all(&self) {
        self.jobs.lock().unwrap().clear();
        *self.offer.lock().unwrap() = None;
        self.write(&[]);
    }

    pub fn len(&self) -> usize {
        self.jobs.lock().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// What the AI should know before it begins with this job.
    pub fn for_the_ai(&self, goal: &str, now: i64) -> Vec<String> {
        let jobs = self.jobs.lock().unwrap();
        let mut lines = Vec::new();
        let lately = jobs.iter().rev().take(3).take_while(|j| now - j.at <= LATELY).collect::<Vec<_>>();
        for job in lately.into_iter().rev() {
            let when = match (now - job.at).max(0) / 60 {
                0 => "just before".to_string(),
                minutes => format!("{minutes} min ago"),
            };
            let mut line = format!("{when} the user asked: \"{}\"", job.goal);
            if !job.steps.is_empty() {
                line.push_str(&format!(". You did: {}", job.steps.join("; ")));
            }
            line.push_str(match (job.ok, job.result.is_empty()) {
                (true, true) => ". It worked.",
                (true, false) => ". It worked: ",
                (false, true) => ". It did not work.",
                (false, false) => ". It did not work: ",
            });
            line.push_str(&job.result);
            lines.push(line);
        }
        let way = jobs
            .iter()
            .rev()
            .filter(|j| j.ok && j.smooth && j.steps.len() > 1 && now - j.at > 60)
            .map(|j| (goal_similarity(&j.goal, goal), j))
            .filter(|(alike, _)| *alike >= ALIKE)
            .max_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, job)) = way {
            lines.push(format!("\"{}\" was done this way before, and it worked: {}", job.goal, job.steps.join("; ")));
        }
        lines
    }

    /// What this user usually asks for after a job like this one.
    pub fn usually_next(&self, goal: &str) -> Option<String> {
        let jobs = self.jobs.lock().unwrap();
        let mut seen = 0;
        // (the newest wording, how often)
        let mut nexts: Vec<(&str, usize)> = Vec::new();
        for pair in jobs.windows(2) {
            let [this, next] = pair else { continue };
            if goal_similarity(&this.goal, goal) < ALIKE {
                continue;
            }
            seen += 1;
            if !next.ok || next.at - this.at > FOLLOWS_WITHIN || goal_similarity(&next.goal, goal) >= ALIKE {
                continue;
            }
            match nexts.iter_mut().find(|(known, _)| goal_similarity(known, &next.goal) >= ALIKE) {
                Some(known) => *known = (&next.goal, known.1 + 1),
                None => nexts.push((&next.goal, 1)),
            }
        }
        nexts
            .into_iter()
            .max_by_key(|(_, times)| *times)
            .filter(|(next, times)| *times >= HABIT && *times * 5 >= seen * 2 && may_be_offered(next))
            .map(|(next, _)| next.to_string())
    }

    /// The job is over: what may come next. Habits first, then what the
    /// AI thinks. Kept until the user answers or does something else.
    pub fn offer(&self, goal: &str, ideas: &[String]) -> Vec<String> {
        let mut next: Vec<String> = Vec::new();
        for idea in self.usually_next(goal).into_iter().chain(ideas.iter().cloned()) {
            let idea = idea.trim().trim_matches('"').to_string();
            let known = next.iter().any(|n| goal_similarity(n, &idea) >= ALIKE);
            if may_be_offered(&idea) && !known && goal_similarity(&idea, goal) < 0.9 && next.len() < 2 {
                next.push(idea);
            }
        }
        *self.offer.lock().unwrap() = (!next.is_empty()).then(|| (Instant::now(), next.clone()));
        next
    }

    /// Is this the answer to the last offer? Any other words end it.
    pub fn answer(&self, said: &str) -> Option<Answer> {
        let (since, next) = self.offer.lock().unwrap().take()?;
        if since.elapsed() > OFFER_LASTS {
            return None;
        }
        let said: String = said.to_lowercase().chars().filter(|c| c.is_alphanumeric() || c.is_whitespace() || is_sign(*c)).collect();
        let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
        const YES: &[&str] = &[
            "yes", "yeah", "yep", "yes do it", "yes please", "do it", "do that", "go on", "sure", "ok do it", "okay do it",
            "please do", "the first one", "first one", "হ্যাঁ", "হ্যা", "হা", "হাঁ", "জি", "জ্বি", "হুম", "করো", "করে দাও", "করে দেন",
            "হ্যাঁ করো", "হ্যাঁ করে দাও", "হ্যা করো", "ঠিক আছে করো", "এটা করো", "প্রথমটা", "ha", "hae", "haa", "ji", "koro", "ha koro",
            "kore dao", "hae koro",
        ];
        const SECOND: &[&str] = &["the second one", "second one", "the second", "দ্বিতীয়টা", "পরেরটা", "2nd one", "ditiyota"];
        const NO: &[&str] = &["no", "nope", "no thanks", "not now", "না", "না থাক", "থাক", "এখন না", "লাগবে না", "na", "na thak", "thak", "lagbe na"];
        if YES.contains(&said.as_str()) {
            return next.into_iter().next().map(Answer::Do);
        }
        if SECOND.contains(&said.as_str()) {
            return next.into_iter().nth(1).map(Answer::Do);
        }
        NO.contains(&said.as_str()).then_some(Answer::No)
    }

    /// A press on an offer says it in full; the offer is then used up.
    pub fn offers(&self) -> Vec<String> {
        let offer = self.offer.lock().unwrap();
        offer.as_ref().filter(|(since, _)| since.elapsed() <= OFFER_LASTS).map(|(_, n)| n.clone()).unwrap_or_default()
    }
}

fn complains(said: &str) -> bool {
    const WORDS: &[&str] = &["wrong", "not that", "not this", "ভুল", "হয়নি", "হয় নাই", "হয়নি", "এটা না", "vul", "bhul", "hoyni", "hoy nai"];
    let low = said.to_lowercase();
    WORDS.iter().any(|word| low.contains(word))
}

/// Bangla vowel signs belong to their letter.
fn is_sign(c: char) -> bool {
    ('\u{0980}'..='\u{09FF}').contains(&c) && c != '\u{09F7}'
}

/// Nothing that costs money, cannot be undone or was hidden is offered.
fn may_be_offered(next: &str) -> bool {
    const NEVER: &[&str] = &[
        "delete", "remove", "erase", "format", "pay", "buy", "purchase", "transfer", "password", "shut down", "shutdown", "restart",
        "uninstall", "মুছ", "ডিলিট", "টাকা", "কিনে", "কিনো", "পেমেন্ট", "পাসওয়ার্ড", "শাটডাউন", "বন্ধ করে দাও পিসি", "…",
    ];
    let low = next.to_lowercase();
    let length = next.chars().count();
    (3..=60).contains(&length) && !NEVER.iter().any(|word| low.contains(word))
}

/// Mail addresses, numbers of six and more digits, and what follows
/// "password" become "…".
pub fn without_secrets(text: &str, longest: usize) -> String {
    const HIDES_NEXT: &[&str] = &["password", "passcode", "pin", "otp", "পাসওয়ার্ড", "পাসওয়ার্ড", "পিন", "ওটিপি"];
    let mut out: Vec<String> = Vec::new();
    let mut hide = 0usize;
    for word in text.split_whitespace() {
        let plain = word.trim_matches(|c: char| c.is_ascii_punctuation() || c == '।').to_lowercase();
        let digits = word.chars().filter(|c| c.is_numeric()).count();
        let secret = hide > 0 || digits >= 6 || (word.contains('@') && word.contains('.'));
        // "password is hunter2"
        hide = match () {
            // "the password for the mail is hunter2": rather too much than one word too little.
            _ if HIDES_NEXT.contains(&plain.as_str()) => 4,
            _ if hide > 0 && ["is", "হলো", "হচ্ছে", "to", "="].contains(&plain.as_str()) => hide,
            _ => hide.saturating_sub(1),
        };
        match secret {
            true if out.last().is_some_and(|w| w == "…") => {}
            true => out.push("…".into()),
            false => out.push(word.into()),
        }
    }
    let text = out.join(" ");
    match text.char_indices().nth(longest) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(at: i64, goal: &str) -> Remembered {
        Remembered { at, goal: goal.into(), ok: true, smooth: true, ..Default::default() }
    }

    #[test]
    fn what_was_done_twice_after_a_job_is_offered_the_third_time() {
        let memory = Memory::default();
        memory.remember(job(0, "open my browser"));
        memory.remember(job(60, "search for football news"));
        assert_eq!(memory.usually_next("open my browser"), None, "once is chance");
        memory.remember(job(5_000, "open my browser"));
        memory.remember(job(5_030, "search football news"));
        memory.remember(job(9_000, "Open my browser please"));
        // Hours later is not "next".
        memory.remember(job(30_000, "write a letter"));
        assert_eq!(memory.usually_next("open my browser").as_deref(), Some("search football news"));
        assert_eq!(memory.usually_next("write a letter"), None);
    }

    #[test]
    fn yes_takes_the_offer_and_anything_else_ends_it() {
        let memory = Memory::default();
        let ideas = ["Send it to my phone".to_string(), "Make it brighter".into(), "A third".into()];
        assert_eq!(memory.offer("make a picture of a cat", &ideas).len(), 2);
        assert_eq!(memory.answer("হ্যাঁ, করে দাও।"), Some(Answer::Do("Send it to my phone".into())));
        assert_eq!(memory.answer("yes"), None, "it is used up");
        memory.offer("make a picture of a cat", &ideas);
        assert_eq!(memory.answer("the second one"), Some(Answer::Do("Make it brighter".into())));
        memory.offer("make a picture of a cat", &ideas);
        assert_eq!(memory.answer("না"), Some(Answer::No));
        memory.offer("make a picture of a cat", &ideas);
        assert_eq!(memory.answer("open Chrome"), None);
        assert_eq!(memory.answer("yes"), None, "the user went on with something else");
        assert!(memory.offer("x y z", &["Delete the old files".into(), "Pay the bill".into()]).is_empty());
    }

    #[test]
    fn the_ai_hears_what_was_just_done_and_what_worked() {
        let memory = Memory::default();
        let steps = |s: &[&str]| s.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        memory.remember(Remembered {
            steps: steps(&["Opening canva.com", "Clicking Continue with email"]),
            ..job(1_000, "log in to canva with my mail someone@example.com")
        });
        memory.remember(Remembered { smooth: false, steps: steps(&["a", "b"]), ..job(90_000, "open the notepad file") });
        let told = memory.for_the_ai("retype my mail", 90_060).join("\n");
        assert!(told.contains("1 min ago the user asked: \"open the notepad file\"") && !told.contains("canva"), "{told}");
        let told = memory.for_the_ai("log in to canva with my mail", 500_000).join("\n");
        assert!(told.contains("Opening canva.com; Clicking Continue"), "{told}");
        assert!(!told.contains("example.com"), "{told}");
        assert!(memory.for_the_ai("open the notepad file", 500_000).is_empty(), "a way with detours is not told");
    }

    #[test]
    fn a_way_the_user_complains_about_is_not_told_again() {
        let memory = Memory::default();
        let way = || vec!["Opening Paint".to_string(), "Clicking Brushes".into()];
        memory.remember(Remembered { steps: way(), ..job(0, "make the sky blue in paint") });
        assert!(!memory.for_the_ai("make the sky blue in paint", 9_000).is_empty());
        memory.remember(job(40, "এটা ভুল হয়েছে, আকাশটা নীল করো"));
        assert!(memory.for_the_ai("make the sky blue in paint", 9_000).is_empty());
    }

    #[test]
    fn secrets_are_not_written_down() {
        let clean = |s: &str| without_secrets(s, 200);
        assert_eq!(clean("mail a.b@c.com to 01712345678 now"), "mail … to … now");
        assert_eq!(clean("my password is hunter2"), "my password …");
        assert_eq!(clean("the password for the mail is hunter2 ok"), "the password … ok");
        assert_eq!(clean("volume 50"), "volume 50");
        assert_eq!(without_secrets("abcdef", 3), "abc…");
    }

    #[test]
    fn it_is_still_there_after_a_restart_and_gone_when_forgotten() {
        let folder = std::env::temp_dir().join(format!("saydesk-memory-{}", crate::protocol::short_id()));
        let file = folder.join("memory.json");
        let memory = Memory::default();
        memory.keep_in(Some(file.clone()));
        for n in 0..MOST as i64 + 5 {
            memory.remember(job(n, &format!("job number {n}")));
        }
        let again = Memory::default();
        again.keep_in(Some(file.clone()));
        assert_eq!(again.len(), MOST);
        again.forget_all();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "[]");
        let _ = std::fs::remove_dir_all(folder);
    }
}
