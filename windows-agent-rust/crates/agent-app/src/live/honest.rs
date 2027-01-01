//! Keeps Gemini to what really happened. It is known to say "done"
//! without having done anything, to read a command out loud instead of
//! giving it, and to act although nobody asked. Telling it not to in the
//! instructions helps only sometimes, so SayDesk looks itself.

use std::time::{Duration, Instant};

use serde_json::Value;

/// Said to Gemini when it acts on its own.
pub const NOBODY_ASKED: &str = "Not done: the user has not said anything since your last answer. \
     Say nothing and wait until they speak.";
/// Said to Gemini when it asks for the same thing twice.
pub const ONCE_IS_ENOUGH: &str = "This was asked for already, and it is done once only. Do not ask for it again. \
     Go on with the next step, or wait for the result.";

const NOT_DONE: &str = "(From SayDesk, not from the user: you said that something is done, but no tool ran after the \
     user's last words, so nothing happened. If they asked for an action, call the tool for it now. If you cannot, \
     say in one short sentence that it is not done.)";
const STILL_RUNS: &str = "(From SayDesk, not from the user: the job is still running and is not done. Say so in a few \
     words. Report the end only when its result has come.)";
const READ_OUT: &str = "(From SayDesk, not from the user: you read a tool call out loud, and nothing happened. Call \
     the tool itself now, and do not speak its name.)";

/// Doing these a second time is never what a single sentence means.
/// Scrolling or pressing a key twice may well be.
const ONCE: &[&str] =
    &["do_task", "open_app", "open_url", "open_folder", "create_file", "create_folder", "web_search", "google_search",
      "youtube_search", "draw_picture"];

#[derive(Default)]
pub struct Honest {
    /// Somebody spoke, or a tool gave its result, and Gemini has not
    /// finished its answer to that.
    cause: bool,
    /// The voice came while Gemini was still on its last answer.
    newer: bool,
    /// Something was done since the user's last words.
    acted: bool,
    runs: Option<(String, Value)>,
    done: Vec<(String, Value)>,
    asked: String,
    said: String,
    /// What SayDesk said before, to know it again as an echo.
    before: String,
    told: bool,
    talked: Option<Instant>,
}

impl Honest {
    /// A person talks, and it goes to Gemini.
    pub fn voice(&mut self, answering: bool) {
        (self.cause, self.newer, self.acted, self.told) = (true, answering, false, false);
        self.done.clear();
        self.asked.clear();
    }

    /// The same sentence goes on.
    pub fn goes_on(&mut self, answering: bool) {
        self.cause = true;
        self.newer |= answering;
    }

    /// SayDesk did something by itself, before Gemini asked.
    pub fn helped(&mut self) {
        self.acted = true;
    }

    /// May this be done? `Some` = no, and this is the answer. `waiting`
    /// are the calls that have not begun, those of Gemini marked true.
    pub fn refuses<'a>(
        &self,
        name: &str,
        args: &Value,
        mut waiting: impl Iterator<Item = (bool, &'a String, &'a Value)>,
    ) -> Option<&'static str> {
        if name == "stop" {
            return None;
        }
        if !self.cause && self.runs.is_none() {
            return Some(NOBODY_ASKED);
        }
        let same = |(n, a): &(String, Value)| n == name && a == args;
        let twice = self.runs.iter().chain(&self.done).any(same)
            || waiting.any(|(asked, n, a)| asked && n == name && a == args);
        (ONCE.contains(&name) && twice).then_some(ONCE_IS_ENOUGH)
    }

    pub fn begins(&mut self, name: &str, args: &Value) {
        self.runs = Some((name.to_string(), args.clone()));
    }

    pub fn ends(&mut self, ok: bool) {
        // A failed one may be tried again.
        self.done.extend(self.runs.take().filter(|_| ok));
        // Also after a failure Gemini has something real to tell.
        (self.cause, self.acted) = (true, true);
    }

    pub fn hears(&mut self, text: &str) {
        self.asked.push_str(text);
    }

    /// Are the words of the user only what SayDesk said itself a moment
    /// ago? It takes a few words: "yes, open it" may well be a repeat.
    pub fn hears_itself(&self) -> bool {
        if self.talked.is_none_or(|at| at.elapsed() > Duration::from_secs(8)) {
            return false;
        }
        let heard = words(&self.asked);
        let said = words(&format!("{} {}", self.before, self.said));
        if heard.len() < 6 {
            return false;
        }
        // The longest row of words both have, in the same order.
        let mut row = vec![0usize; said.len() + 1];
        for word in &heard {
            let mut corner = 0;
            for (i, other) in said.iter().enumerate() {
                let up = row[i + 1];
                row[i + 1] = if word == other { corner + 1 } else { up.max(row[i]) };
                corner = up;
            }
        }
        row[said.len()] * 100 >= heard.len() * 85
    }

    /// It was an echo: nothing of it counts.
    pub fn was_echo(&mut self) {
        (self.cause, self.newer) = (false, false);
        self.asked.clear();
    }

    /// Words of Gemini. `Some` = they are not true; tell it this.
    pub fn says(&mut self, text: &str) -> Option<&'static str> {
        self.talked = Some(Instant::now());
        self.said.push_str(text);
        let wrong = self.check();
        // The end of this answer is not the end of the next.
        self.newer |= wrong.is_some();
        wrong
    }

    fn check(&mut self) -> Option<&'static str> {
        if self.told {
            return None;
        }
        let wrong = if reads_a_call(&self.said) {
            READ_OUT
        } else if self.acted || self.asked.trim().is_empty() || is_question(&self.asked) || !claims_done(&self.said) {
            return None;
        } else if self.runs.is_some() {
            STILL_RUNS
        } else {
            NOT_DONE
        };
        self.told = true;
        self.cause = true;
        self.said.clear();
        Some(wrong)
    }

    /// Gemini is done talking. `works`: but not with the wish itself.
    pub fn turn_over(&mut self, works: bool) -> Option<&'static str> {
        // The user's words are sometimes written down only now.
        let wrong = self.check();
        self.before = std::mem::take(&mut self.said);
        if wrong.is_none() && !self.newer && !works {
            self.cause = false;
        }
        self.newer = false;
        wrong
    }
}

fn words(text: &str) -> Vec<String> {
    plain(text)
        .split(|c: char| c.is_whitespace() || ".,!?।;:\"'“”()-".contains(c))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// "য়" can be written in two ways that look the same.
fn plain(text: &str) -> String {
    text.to_lowercase().replace('\u{9df}', "\u{9af}\u{9bc}").replace('’', "'")
}

fn is_question(text: &str) -> bool {
    let text = plain(text);
    let begins = ["did ", "have you", "has ", "is ", "are ", "was ", "were ", "what ", "why ", "who ", "when ", "how "];
    text.contains('?')
        || begins.iter().any(|b| text.trim_start().starts_with(b))
        || ["করেছ", "করেছেন", "করছ", "হয়েছে", "হইছে", "হলো", "দিয়েছ", "korecho", "korecen", "hoyeche", "hoise"]
            .iter()
            .any(|w| text.contains(&plain(w)))
}

/// Does it say that an action is finished?
fn claims_done(text: &str) -> bool {
    const DONE: &[&str] = &[
        "opened", "sent", "created", "made", "clicked", "typed", "closed", "searched", "started", "played", "deleted",
        "saved", "moved", "copied", "pasted", "written", "wrote", "renamed", "turned", "finished", "completed",
    ];
    const DONE_BN: &[&str] = &[
        "করেছি", "খুলেছি", "পাঠিয়েছি", "দিয়েছি", "বানিয়েছি", "লিখেছি", "ফেলেছি", "চালিয়েছি", "হয়ে গেছে",
        "হয়ে গিয়েছে", "করা হয়েছে", "খোলা হয়েছে", "পাঠানো হয়েছে", "korechi", "korsi", "khulechi", "pathiyechi", "diyechi",
        "kore disi", "khule disi", "hoye geche", "hoye gese",
    ];
    const NOT: &[&str] = &[
        "not", "n't", "cannot", "unable", "before", "once", "if", "when", "after", "না", "নি", "নাই", "পারিনি", "যদি", "হলে",
    ];
    plain(text).split_inclusive(['.', '!', '?', '।', '\n']).any(|sentence| {
        if sentence.ends_with('?') {
            return false;
        }
        let all = words(sentence);
        let has = |list: &[&str]| all.iter().any(|w| list.contains(&w.as_str()));
        if has(NOT) || sentence.contains("n't") || all.iter().any(|w| w.ends_with("নি")) {
            return false;
        }
        let mine = sentence.contains("i've") || sentence.contains("has been") || sentence.contains("i have ")
            || all.first().is_some_and(|w| w == "i" || w == "opened" || w == "sent" || w == "done");
        (mine && (has(DONE) || all.first().is_some_and(|w| w == "done")))
            || ["it's done", "all done", "is done", "is open now", "is now open"].iter().any(|d| sentence.contains(d))
            || DONE_BN.iter().any(|d| sentence.contains(&plain(d)))
    })
}

/// Gemini sometimes speaks "call:open_app{name:...}" and then waits.
fn reads_a_call(text: &str) -> bool {
    let text = plain(text);
    if text.contains("call:") || text.contains("default_api") || text.contains("tool_code") {
        return true;
    }
    super::tools::function_declarations().as_array().is_some_and(|tools| {
        tools.iter().filter_map(|t| t["name"].as_str()).filter(|name| name.contains('_')).any(|name| {
            text.match_indices(name).any(|(at, _)| text[at + name.len()..].trim_start().starts_with(['{', '(']))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn none() -> std::iter::Empty<(bool, &'static String, &'static Value)> {
        std::iter::empty()
    }

    fn asked(words: &str) -> Honest {
        let mut honest = Honest::default();
        honest.voice(false);
        honest.hears(words);
        honest
    }

    #[test]
    fn nothing_is_done_that_nobody_asked_for() {
        let chrome = json!({ "name": "chrome" });
        let mut honest = Honest::default();
        assert_eq!(honest.refuses("open_app", &chrome, none()), Some(NOBODY_ASKED));
        assert_eq!(honest.refuses("stop", &json!({}), none()), None, "stopping is always allowed");
        honest.voice(false);
        assert_eq!(honest.refuses("open_app", &chrome, none()), None);
        honest.begins("open_app", &chrome);
        honest.ends(true);
        assert_eq!(honest.refuses("type_text", &json!({ "text": "x" }), none()), None, "the next step of the same wish");
        assert_eq!(honest.turn_over(false), None);
        assert_eq!(honest.refuses("type_text", &json!({ "text": "x" }), none()), Some(NOBODY_ASKED));
        // The user spoke while Gemini was still answering the last thing.
        honest.voice(true);
        honest.turn_over(false);
        assert_eq!(honest.refuses("open_app", &chrome, none()), None);
        honest.turn_over(false);
        assert_eq!(honest.refuses("open_app", &chrome, none()), Some(NOBODY_ASKED));
    }

    #[test]
    fn the_same_job_is_not_done_twice() {
        let goal = json!({ "goal": "send salam to Rahim" });
        let mut honest = asked("send salam to Rahim");
        honest.begins("do_task", &goal);
        assert_eq!(honest.refuses("do_task", &goal, none()), Some(ONCE_IS_ENOUGH));
        honest.ends(true);
        assert_eq!(honest.refuses("do_task", &goal, none()), Some(ONCE_IS_ENOUGH));
        assert_eq!(honest.refuses("scroll", &json!({}), none()), None);
        honest.begins("scroll", &json!({}));
        honest.ends(true);
        assert_eq!(honest.refuses("scroll", &json!({}), none()), None, "twice is fine for scrolling");
        honest.voice(false);
        assert_eq!(honest.refuses("do_task", &goal, none()), None, "asked for once more");
        honest.begins("do_task", &goal);
        honest.ends(false);
        assert_eq!(honest.refuses("do_task", &goal, none()), None, "it failed; try again");
    }

    #[test]
    fn done_is_believed_only_after_something_was_done() {
        for (wish, answer) in [
            ("open chrome", "I've opened Chrome for you."),
            ("open chrome", "Done! Chrome is open now."),
            ("ভাইকে সালাম পাঠাও", "ঠিক আছে, সালাম পাঠিয়ে দিয়েছি।"),
            ("একটা folder বানাও", "Folder বানানো হয়ে গেছে।"),
            ("chrome kholo", "Ji, khule disi."),
        ] {
            let mut honest = asked(wish);
            assert_eq!(honest.says(answer), Some(NOT_DONE), "{answer}");
            assert_eq!(honest.says(answer), None, "told once is enough");
            let mut honest = asked(wish);
            honest.begins("open_app", &json!({}));
            assert_eq!(honest.says(answer), Some(STILL_RUNS), "{answer}");
            let mut honest = asked(wish);
            honest.begins("open_app", &json!({}));
            honest.ends(true);
            assert_eq!(honest.says(answer), None, "{answer}");
        }
        for (wish, answer) in [
            ("open chrome", "Opening Chrome."),
            ("open chrome", "I have not opened it. Which one do you mean?"),
            ("open chrome", "Should I say that it's done?"),
            ("did you send it?", "Yes, I've sent it."),
            ("পাঠিয়েছ? হয়েছে?", "হ্যাঁ, পাঠিয়ে দিয়েছি।"),
            ("ভাইকে সালাম পাঠাও", "ওটা এখনো পাঠানো হয়নি।"),
            ("how are you", "I am fine, thank you."),
            ("open chrome", "I will tell you when it is done."),
        ] {
            assert_eq!(asked(wish).says(answer), None, "{answer}");
        }
        // The words of the user came late.
        let mut honest = asked("");
        assert_eq!(honest.says("I've opened Chrome."), None);
        honest.hears("open chrome");
        assert_eq!(honest.turn_over(false), Some(NOT_DONE));
        assert_eq!(honest.refuses("open_app", &json!({}), none()), None, "now it may do it");
    }

    #[test]
    fn a_call_that_is_read_out_is_noticed() {
        for text in ["call:open_app{name:chrome}", "open_app(name=\"chrome\")", "default_api.open_app"] {
            assert_eq!(asked("open chrome").says(text), Some(READ_OUT), "{text}");
        }
        assert_eq!(asked("open chrome").says("I can call open app for you"), None);
    }

    #[test]
    fn its_own_words_are_no_command() {
        let mut honest = Honest::default();
        honest.says("There are three people with that name. Please tell me which one you mean.");
        honest.turn_over(false);
        honest.voice(false);
        honest.hears("three people with that name please tell me which one");
        assert!(honest.hears_itself());
        honest.was_echo();
        assert_eq!(honest.refuses("open_app", &json!({}), none()), Some(NOBODY_ASKED));
        honest.voice(false);
        honest.hears("the second one please, and then send him my message");
        assert!(!honest.hears_itself());
        honest.voice(false);
        honest.hears("which one");
        assert!(!honest.hears_itself(), "too short to be sure");
    }
}
