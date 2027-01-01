//! How people really say things: "can you close chrome for me",
//! "notepad e likho hello", "chrome খুলে youtube-এ যাও", "write hello
//! and save it".
//!
//! `read` turns one sentence into the built-in commands it asks for.
//! It sits in front of the keyword parser in `parser`: polite words are
//! dropped, typing / open / close / search are understood in English,
//! Bangla and Banglish word order, and a chain of steps becomes several
//! commands. It never guesses: a sentence with a part it does not know
//! stays unknown as a whole and goes to the AI, and a sentence with a
//! missing part ("close") gets one short question.

use crate::app_launch::{resolve_known_app, MatchKind};
use crate::parser::{self, ParsedCommand};
use serde_json::{json, Map, Value};

/// What a sentence asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Reading {
    /// Built-in commands, in order.
    Run(Vec<ParsedCommand>),
    /// One part is missing. Ask this; the next text is the answer.
    Ask(Missing),
    /// Not built in: a job for the AI, or not understood.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    TextToType,
    AppToOpen,
    AppToClose,
}

impl Missing {
    pub fn question(self) -> &'static str {
        match self {
            Missing::TextToType => "What should I write?",
            Missing::AppToOpen => "Which app should I open?",
            Missing::AppToClose => "Which app should I close?",
        }
    }

    /// The command once the user has answered. `None` when the answer
    /// is not an answer (a long sentence instead of an app name).
    pub fn answer(self, text: &str) -> Option<ParsedCommand> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        match self {
            Missing::TextToType => {
                Some(command("type_text", &[("text", json!(parser::strip_quotes(text)))]))
            }
            Missing::AppToOpen | Missing::AppToClose => {
                // "open notepad" is a new command, not the answer.
                let list = words(text);
                let own_verb = list.iter().any(|w| is_open(&w.norm) || is_close(&w.norm) || is_write(&w.norm));
                let other = matches!(read(text), Reading::Run(steps)
                    if steps.iter().any(|s| !s.command.starts_with("open_")));
                if own_verb || other {
                    return None;
                }
                let name = join(&content(&list));
                if name.is_empty() || name.split(' ').count() > 4 {
                    return None;
                }
                Some(if self == Missing::AppToOpen {
                    open_target(&name)
                } else {
                    command("close_app", &[("name", json!(name))])
                })
            }
        }
    }
}

fn command(name: &str, pairs: &[(&str, Value)]) -> ParsedCommand {
    let mut params = Map::new();
    for (key, value) in pairs {
        params.insert((*key).to_string(), value.clone());
    }
    ParsedCommand { command: name.to_string(), params }
}

// ---------------- words ---------------------------------------------------

/// One spoken word: where it is in the text, and what it means after
/// spelling variants are folded together.
#[derive(Debug, Clone)]
struct Word {
    start: usize,
    end: usize,
    norm: String,
    /// It carried an "in / at" ending: "notepad-এ", "নোটপ্যাডে".
    at: bool,
    /// Punctuation after it that can end a step.
    stop: bool,
}

const EDGE_PUNCT: &str = ",!?।;:：\"'“”‘’()[]{}.";

fn words(text: &str) -> Vec<Word> {
    let mut out = Vec::new();
    let mut start = None;
    let ends = text.char_indices().chain(std::iter::once((text.len(), ' ')));
    for (i, c) in ends {
        if !c.is_whitespace() {
            start.get_or_insert(i);
            continue;
        }
        let Some(from) = start.take() else { continue };
        let raw = &text[from..i];
        let folded = parser::fold_letters(raw);
        let bare = folded.trim_matches(|c| EDGE_PUNCT.contains(c));
        if bare.is_empty() {
            continue;
        }
        let spelled = parser::token_variant(bare).unwrap_or(bare);
        let (norm, at) = match parser::noun_with_ending(spelled) {
            Some((noun, at)) => (noun, at),
            None => (spelled.to_string(), false),
        };
        // A variant can be two words ("বন্ধকরো" -> "বন্ধ করো").
        for part in norm.split(' ') {
            out.push(Word {
                start: from,
                end: i,
                norm: part.to_string(),
                at,
                stop: raw.ends_with([',', ';', '।', '!', '?', '.']),
            });
        }
    }
    out
}

fn join(list: &[&Word]) -> String {
    list.iter().map(|w| w.norm.as_str()).collect::<Vec<_>>().join(" ")
}

fn any(list: &[Word], set: &[&str]) -> bool {
    list.iter().any(|w| set.contains(&w.norm.as_str()))
}

/// "do / give / keep": the tail of a Bangla verb, no meaning alone.
fn is_helper(n: &str) -> bool {
    matches!(n, "করো" | "করে" | "দাও" | "ফেলো" | "ফেলুন")
}

fn is_filler(n: &str) -> bool {
    is_helper(n)
        || matches!(
            n,
            "please" | "প্লিজ" | "plz" | "pls" | "kindly" | "just" | "now" | "এখন" | "ekhon"
                | "the" | "a" | "an" | "my" | "আমার" | "amar" | "একটু" | "তো" | "টা" | "টি"
                | "app" | "অ্যাপ" | "application" | "program" | "up" | "এ" | "e" | "te" | "তে"
                | "কে" | "ke" | "ভাই" | "bhai" | "again" | "আবার" | "একটা" | "ekta" | "for" | "me"
        )
}

fn content(list: &[Word]) -> Vec<&Word> {
    list.iter().filter(|w| !is_filler(&w.norm)).collect()
}

fn is_open(n: &str) -> bool {
    matches!(
        n,
        "open" | "opem" | "opn" | "opne" | "oepn" | "opeen" | "openn" | "start" | "launch" | "run" | "খোলো"
            | "খুলে" | "ওপেন" | "চালু" | "চালাও" | "চালিয়ে"
    )
}

fn is_close(n: &str) -> bool {
    matches!(n, "close" | "বন্ধ" | "quit" | "exit" | "kill")
}

/// Verbs that come after their object ("hello likho").
fn is_write_after(n: &str) -> bool {
    matches!(
        n,
        "লেখো" | "লিখো" | "লিখে" | "লেখ" | "লিখ" | "লিখুন" | "লেখুন" | "লিখেন" | "লেখেন" | "লিখেদাও"
            | "likho" | "lekho" | "likhe" | "likhun" | "lekhun" | "likhen" | "lekhen" | "likh"
            | "lekh" | "likhedao" | "টাইপ"
    )
}

fn is_write(n: &str) -> bool {
    is_write_after(n) || matches!(n, "write" | "type")
}

fn is_here(n: &str) -> bool {
    matches!(n, "here" | "এখানে" | "ekhane")
}

fn is_then(n: &str) -> bool {
    matches!(n, "then" | "tarpor" | "erpor" | "afterwards")
        || n.starts_with("তারপর")
        || n.starts_with("এরপর")
}

fn is_and(n: &str) -> bool {
    matches!(n, "and" | "&" | "ar" | "আর" | "এবং" | "ebong")
}

const MUSIC: &[&str] = &[
    "music", "song", "songs", "গান", "গানটা", "video", "ভিডিও", "মিউজিক", "audio", "media",
];
const BROWSERS: &[&str] = &[
    "chrome", "ক্রোম", "edge", "এজ", "firefox", "ফায়ারফক্স", "brave", "opera", "browser",
    "ব্রাউজার",
];

/// A known app when the words are exactly its name (or one spelling
/// slip away), never a longer sentence that starts with one.
fn known_app(name: &str) -> bool {
    resolve_known_app(name).is_some_and(|r| !r.kind.is_phrase())
}

fn known_app_exact(name: &str) -> bool {
    resolve_known_app(name).is_some_and(|r| matches!(r.kind, MatchKind::Exact | MatchKind::Alias))
}

fn known_place(name: &str) -> bool {
    parser::known_site(name).is_some() || known_app(name)
}

/// "in word", "in code": the end of a normal sentence as often as an
/// app name, so they only count when said first ("in word write …").
fn everyday_word(name: &str) -> bool {
    matches!(
        name,
        "code" | "access" | "control" | "files" | "store" | "photo" | "photos" | "ছবি" | "clock"
            | "alarm" | "alarms" | "setting" | "settings" | "terminal" | "camera" | "zoom" | "snip" | "steam" | "edge" | "notion" | "slack" | "discord" | "opera" | "brave"
            | "studio64"
    )
}

// ---------------- polite words ----------------------------------------------

/// Drop "can you", "please", "for me", "ভাই" around a request.
fn polite(text: &str) -> &str {
    const HEAD: &[&[&str]] = &[
        &["i", "would", "like", "you", "to"], &["i", "would", "like", "to"],
        &["i", "want", "you", "to"], &["i", "need", "you", "to"],
        &["i", "want", "to"], &["i", "need", "to"],
        &["can", "you"], &["could", "you"], &["would", "you"], &["will", "you"], &["can", "u"],
        &["দয়া", "করে"], &["doya", "করে"],
        &["please"], &["plz"], &["pls"], &["প্লিজ"], &["kindly"], &["hey"], &["hi"], &["ok"],
        &["okay"], &["saydesk"], &["just"], &["now"], &["ভাই"], &["bhai"], &["tumi"], &["apni"],
        &["তুমি"], &["আপনি"], &["আচ্ছা"], &["প্রথমে"], &["prothome"], &["accha"], &["acha"], &["শোনো"], &["shono"],
    ];
    const TAIL: &[&[&str]] = &[
        &["for", "me"], &["right", "now"], &["thank", "you"], &["thanks"], &["please"], &["plz"],
        &["pls"], &["প্লিজ"], &["now"], &["ভাই"], &["bhai"], &["তো"], &["to"],
    ];
    let list = words(text);
    let (mut from, mut to) = (0, list.len());
    let hit = |phrase: &[&str], at: usize| {
        list[at..].iter().zip(phrase).filter(|(w, p)| w.norm == **p).count() == phrase.len()
    };
    while let Some(p) = HEAD.iter().find(|p| to - from > p.len() && hit(p, from)) {
        from += p.len();
    }
    while let Some(p) = TAIL.iter().find(|p| to - from > p.len() && hit(p, to - p.len())) {
        to -= p.len();
    }
    match (list.get(from), list.get(to.wrapping_sub(1))) {
        (Some(first), Some(last)) => &text[first.start..last.end],
        _ => text,
    }
}

/// "don't close chrome", "chrome bondho koro na": never run the
/// opposite of what was said.
fn is_negated(list: &[Word]) -> bool {
    // "khule dao na" is a friendly "go on, open it", not a "don't".
    if let [.., give, na] = list {
        if give.norm == "দাও" && matches!(na.norm.as_str(), "না" | "na") {
            return false;
        }
    }
    list.len() > 1
        && (any(list, &["don't", "dont", "don’t", "never", "না", "not"])
            || list.last().is_some_and(|w| w.norm == "na"))
}

// ---------------- typing ----------------------------------------------------

enum Typing {
    Text { app: Option<String>, text: String },
    /// "write a story": the words do not exist yet.
    MakeItUp,
    NothingToType,
}

/// "write hello", "hello likho", "notepad e likho hello", "type hello
/// in notepad", "লেখো: হ্যালো". What is typed is always the user's
/// own letters, never the folded spelling.
fn typing(text: &str) -> Option<Typing> {
    let list = words(text);
    // "enter this text hello" / "enter the text: hello".
    if let [a, b, c, ..] = list.as_slice() {
        if a.norm == "enter" && matches!(b.norm.as_str(), "this" | "the" | "my") && c.norm == "text" {
            return Some(literal(text[c.end..].trim_start_matches([':', '：', ' '])));
        }
    }
    let verb = list.iter().position(|w| is_write(&w.norm))?;

    // After a colon every letter counts: "type: hello in notepad".
    if let Some(colon) = text.find([':', '：']) {
        let head = list.iter().take_while(|w| w.end <= colon + '：'.len_utf8()).count();
        if head > verb && head <= verb + 4 {
            if let Some(app) = lead_app(&list[..verb]) {
                let after = colon + text[colon..].chars().next().map_or(1, char::len_utf8);
                return Some(match literal(&text[after..]) {
                    Typing::Text { text, .. } => Typing::Text { app, text },
                    other => other,
                });
            }
        }
    }

    // Verb first, maybe with a place in front of it.
    if let Some(app) = lead_app(&list[..verb]) {
        let mut next = verb + 1;
        while list.get(next).is_some_and(|w| is_helper(&w.norm)) {
            next += 1;
        }
        if list.get(next).is_some_and(|w| is_here(&w.norm)) && list.len() > next + 1 {
            next += 1;
        }
        if list.len() > next + 2
            && matches!(list[next].norm.as_str(), "this" | "the")
            && matches!(list[next + 1].norm.as_str(), "text" | "word" | "words")
        {
            next += 2;
        }
        let Some(first) = list.get(next) else {
            return Some(Typing::NothingToType);
        };
        let body = text[first.start..].trim();
        if parser::strip_quotes(body) != body {
            return Some(Typing::Text { app, text: parser::strip_quotes(body).to_string() });
        }
        let rest = &list[next..];
        if is_make_it_up(rest, list[verb].norm == "type" || list[verb].norm == "টাইপ") {
            return Some(Typing::MakeItUp);
        }
        if app.is_none() {
            if let Some((cut, place)) = trailing_app(rest) {
                let kept = text[first.start..rest[cut - 1].end].trim();
                return Some(Typing::Text { app: Some(place), text: kept.to_string() });
            }
        }
        if rest.iter().all(|w| matches!(w.norm.as_str(), "it" | "this" | "এটা" | "that" | "something")) {
            return Some(Typing::NothingToType);
        }
        return Some(Typing::Text { app, text: body.to_string() });
    }

    // Verb last: "hello likho", "notepad e hello likhe dao".
    let verb = list.iter().rposition(|w| is_write_after(&w.norm))?;
    let tail_ok = list[verb + 1..].iter().all(|w| is_filler(&w.norm) || is_here(&w.norm));
    if !tail_ok || verb == 0 {
        return None;
    }
    let mut from = 0;
    while from < verb && (is_here(&list[from].norm) || matches!(list[from].norm.as_str(), "please" | "প্লিজ")) {
        from += 1;
    }
    let mut app = None;
    for take in (1..=3.min(verb - from)).rev() {
        let name = join(&list[from..from + take].iter().collect::<Vec<_>>());
        let placed = list[from + take - 1].at
            || list.get(from + take).is_some_and(|w| matches!(w.norm.as_str(), "এ" | "e" | "te" | "তে"));
        if placed && known_app(&name) {
            from += take;
            while from < verb && matches!(list[from].norm.as_str(), "এ" | "e" | "te" | "তে") {
                from += 1;
            }
            app = Some(name);
            break;
        }
    }
    let body = &list[from..verb];
    if body.is_empty() || body.iter().all(|w| matches!(w.norm.as_str(), "এটা" | "this" | "it" | "eita" | "এইটা")) {
        return Some(Typing::NothingToType);
    }
    // "notepad kholo hello likho" is two steps, not one text.
    if app.is_none() && body.iter().any(|w| is_open(&w.norm)) && body.iter().any(|w| known_place(&w.norm)) {
        return None;
    }
    if is_make_it_up(body, false) {
        return Some(Typing::MakeItUp);
    }
    let kept = text[body[0].start..body[body.len() - 1].end].trim();
    Some(Typing::Text { app, text: parser::strip_quotes(kept).to_string() })
}

fn literal(body: &str) -> Typing {
    let body = parser::strip_quotes(body.trim());
    if body.is_empty() {
        Typing::NothingToType
    } else {
        Typing::Text { app: None, text: body.to_string() }
    }
}

/// The words before a typing verb: nothing that matters (`Some(None)`),
/// an app to type into (`Some(Some(name))`), or a real sentence (`None`).
fn lead_app(lead: &[Word]) -> Option<Option<String>> {
    let kept: Vec<&Word> = lead
        .iter()
        .filter(|w| {
            !is_filler(&w.norm) && !is_here(&w.norm)
                && !matches!(w.norm.as_str(), "can" | "could" | "will" | "would" | "you" | "in" | "into" | "on")
                && !is_open(&w.norm) && !is_and(&w.norm)
        })
        .collect();
    if kept.is_empty() {
        // "open write hello" names no app; the open verb is noise only
        // next to one.
        return if lead.iter().any(|w| is_open(&w.norm)) { None } else { Some(None) };
    }
    let name = join(&kept);
    (kept.len() <= 3 && known_app(&name)).then_some(Some(name))
}

/// "hello in notepad" -> how many words stay, and the app.
fn trailing_app(body: &[Word]) -> Option<(usize, String)> {
    let at = body.iter().rposition(|w| matches!(w.norm.as_str(), "in" | "into" | "inside" | "on"))?;
    if at == 0 || body.len() - at > 5 {
        return None;
    }
    let name = join(&content(&body[at + 1..]));
    (!name.is_empty() && known_app_exact(&name) && !everyday_word(&name)).then_some((at, name))
}

fn is_make_it_up(body: &[Word], literal_verb: bool) -> bool {
    const PIECES: &[&str] = &[
        "story", "email", "mail", "letter", "poem", "essay", "article", "paragraph", "application",
        "report", "summary", "reply", "blog", "caption", "script", "code", "program", "speech",
        "golpo", "kobita", "chithi", "rochona", "dorkhasto", "কবিতা", "চিঠি", "ইমেইল", "ইমেল",
        "মেইল", "রচনা", "দরখাস্ত", "আবেদন", "রিপোর্ট", "প্যারাগ্রাফ",
    ];
    let piece = |w: &Word| PIECES.contains(&w.norm.as_str()) || w.norm.starts_with("গল্প");
    let first = body.first().map(|w| w.norm.as_str()).unwrap_or("");
    let counted = matches!(first, "a" | "an" | "some" | "একটা" | "একটি" | "ekta" | "akta" | "me" | "short" | "my");
    if matches!(first, "about" | "something") && body.len() > 1 {
        return true;
    }
    let near = body.iter().take(5).any(piece);
    if literal_verb {
        counted && near
    } else {
        near && (counted || body.len() <= 3 || body.iter().any(|w| {
            matches!(w.norm.as_str(), "about" | "for" | "নিয়ে" | "niye" | "জন্য" | "jonno" | "সম্পর্কে" | "somporke")
        }))
    }
}

// ---------------- one command -------------------------------------------------

enum One {
    Is(ParsedCommand),
    /// Not one built-in command; the keyword parser must not guess.
    No,
    /// Nothing special here: let the keyword parser look at it.
    Pass,
}

fn open_target(name: &str) -> ParsedCommand {
    if let Some(site) = parser::known_site(name) {
        return command("open_url", &[("url", json!(site))]);
    }
    command("open_app", &[("name", json!(name))])
}

fn web_search(youtube: bool, query: &str) -> ParsedCommand {
    let mut encoded = String::new();
    for byte in query.trim().bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(byte as char)
            }
            b' ' => encoded.push('+'),
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    let url = format!("{}{encoded}", if youtube { YOUTUBE_SEARCH } else { GOOGLE_SEARCH });
    command("open_url", &[("url", json!(url))])
}

/// The user's own words for these positions, punctuation trimmed.
fn raw_words(text: &str, list: &[&Word]) -> String {
    list.iter()
        .map(|w| text[w.start..w.end].trim_matches(|c| ",!?।;:\"“”‘’".contains(c)))
        .collect::<Vec<_>>()
        .join(" ")
}

const YOUTUBE_SEARCH: &str = "https://www.youtube.com/results?search_query=";
const GOOGLE_SEARCH: &str = "https://www.google.com/search?q=";
const YOUTUBE: &[&str] = &["youtube", "ইউটিউব"];
const GOOGLE: &[&str] = &["google", "গুগল"];

/// "SayDesk, switch yourself off" / "SayDesk চালু হও": `Some(true)` =
/// on, `Some(false)` = off. Without the name only words that can mean
/// nobody else ("বন্ধ হও"), so "stop" still stops the job and no more.
pub fn power(text: &str) -> Option<bool> {
    // The small speech model hears "say desk" and "সে ডেস্ক" too.
    let mut said = format!(" {} ", parser::fold_letters(text).to_lowercase().replace(|c: char| EDGE_PUNCT.contains(c), " "));
    said = said.split_whitespace().map(|w| parser::token_variant(w).unwrap_or(w)).collect::<Vec<_>>().join(" ");
    said = format!(" {said} ");
    let mut named = false;
    for name in ["saydesk", "say desk", "say disk", "said desk", "saydisk", "সেডেস্ক", "সে ডেস্ক", "সেইডেস্ক", "সাইডেস্ক", "সেডেক্স"] {
        for tail in ["", "টা", "কে", "টাকে", "ke", "ta", "take"] {
            let whole = format!(" {name}{tail} ");
            if said.contains(&whole) {
                named = true;
                said = said.replacen(&whole, " ", 1);
            }
        }
    }
    let rest: Vec<&str> = said
        .split_whitespace()
        .filter(|w| {
            !matches!(
                *w,
                "hey" | "hi" | "hello" | "ok" | "okay" | "please" | "প্লিজ" | "plz" | "now" | "এখন" | "ekhon" | "তুমি" | "tumi"
                    | "এই" | "হেই" | "ভাই" | "bhai" | "the" | "app" | "অ্যাপ" | "একদম" | "পুরোপুরি" | "completely" | "fully"
                    | "নিজে" | "নিজেই" | "নিজেকে" | "থেকে" | "nije" | "theke" | "yourself" | "itself" | "আবার" | "abar" | "again"
                    | "তো" | "to" | "can" | "you" | "করো" | "দাও" | "করে" | "for" | "me" | "my" | "আমার" | "amar"
            )
        })
        .collect();
    let itself = said.contains(" yourself ") || said.contains(" নিজে");
    match rest.join(" ").as_str() {
        "বন্ধ হও" | "বন্ধ হয়ে যাও" | "বন্ধ হয়ে" | "বন্ধ how" | "বন্ধ hou" | "বন্ধ hoo" | "বন্ধ hoye যাও"
        | "bondho how" | "bondho hou" | "bondho hoo" | "bondho hoye যাও" | "bondho hoye" => Some(false),
        "চালু হও" | "চালু হয়ে যাও" | "চালু how" | "চালু hou" | "চালু hoo" | "chalu how" | "chalu hou" | "chalu hoo"
        | "chalo how" | "wake up" => Some(true).filter(|_| named || !rest.contains(&"wake")),
        "stop" | "off" | "বন্ধ" | "bondho" | "turn off" | "off turn" | "switch off" | "shut down" | "shutdown" | "quit" | "exit" | "close"
        | "sleep" | "go sleep" | "ঘুমাও" | "ghumao" | "থামো" | "স্টপ" | "off হও" | "off how" | "stop হও" => {
            (named || itself).then_some(false)
        }
        "on" | "চালু" | "chalu" | "open" | "ওপেন" | "start" | "স্টার্ট" | "launch" | "run" | "turn on" | "switch on" | "wake" | "খোলো"
        | "kholo" | "ওঠো" | "উঠো" | "জাগো" | "on হও" | "start হও" | "open হও" => (named || itself).then_some(true),
        _ => None,
    }
}

/// "File > Save as > PNG picture", "click File > Save as": the names in
/// their order.
fn menu_path(text: &str) -> Option<ParsedCommand> {
    if !text.contains(['>', '→', '»', '›']) || text.contains("://") {
        return None;
    }
    const AROUND: &[&str] = &[
        "click", "ক্লিক", "select", "সিলেক্ট", "choose", "press", "open", "go", "to", "on", "in", "please", "প্লিজ", "করো", "করুন", "করে",
        "দাও", "যাও", "চাপো", "এ", "তে", "koro", "jao", "menu-তে", "মেনুতে", "থেকে", "theke", "from",
    ];
    let around = |w: &&str| AROUND.contains(&w.trim_matches(|c| EDGE_PUNCT.contains(c)).to_lowercase().as_str());
    let parts: Vec<&str> = text.split(['>', '→', '»', '›']).collect();
    let last = parts.len() - 1;
    let mut names = Vec::new();
    for (at, part) in parts.iter().enumerate() {
        let mut words: Vec<&str> = part.split_whitespace().collect();
        while at == 0 && words.len() > 1 && words.first().is_some_and(around) {
            words.remove(0);
        }
        // "Zoom in" and "Log on" are names; only the first words may go.
        while at == last && words.len() > 1 && words.last().is_some_and(|w| around(w) && !w.is_ascii()) {
            words.pop();
        }
        let name = words.join(" ");
        let name = name.trim_end_matches("-এ").trim_end_matches("-তে").trim_matches(['"', '\'', '।']).trim().to_string();
        if name.is_empty() || name.chars().count() > 50 || !name.chars().any(char::is_alphabetic) {
            return None;
        }
        names.push(name);
    }
    (2..=8).contains(&names.len()).then(|| command("click_path", &[("path", json!(names))]))
}

/// "draw a cat", "পেইন্টে একটা বিড়াল আঁকো": a picture SayDesk knows.
/// Any other picture is thought up by the AI.
fn drawing(text: &str, list: &[Word]) -> One {
    let draw = |n: &str| {
        matches!(
            n,
            "draw" | "sketch" | "আঁকো" | "আঁক" | "আঁকুন" | "আঁকেন" | "আঁকাও" | "আঁকা" | "এঁকে" | "আকো" | "আঁকবে" | "ako" | "aako" | "anko"
                | "aanko" | "ake" | "eke" | "enke" | "aka"
        )
    };
    if !list.iter().any(|w| draw(&w.norm)) {
        return One::Pass;
    }
    let paint = |n: &str| matches!(n, "paint" | "পেইন্ট" | "পেইন্টে" | "paint-এ" | "paint-e" | "painte" | "mspaint" | "ms");
    let screen = |n: &str| matches!(n, "screen" | "স্ক্রিন" | "স্ক্রিনে" | "স্ক্রীন" | "স্ক্রীনে" | "screen-এ" | "screene" | "স্ক্রিনের" | "স্ক্রীনের");
    let kept: Vec<&Word> = list
        .iter()
        .filter(|w| {
            let n = w.norm.as_str();
            !(draw(n) || paint(n) || screen(n) || is_helper(n) || is_open(n)
                || matches!(
                    n,
                    "in" | "on" | "at" | "over" | "with" | "এ" | "e" | "te" | "তে" | "উপর" | "উপরে" | "ওপর" | "ওপরে" | "মধ্যে" | "ভেতরে" | "ভিতরে"
                        | "upor" | "upore" | "app" | "অ্যাপ" | "tool" | "টুল" | "টুলে" | "go" | "যাও" | "to" | "এখানে" | "here" | "my" | "আমার" | "amar"
                ))
        })
        .collect();
    let what = raw_words(text, &kept);
    if crate::sketch::known(&what, true).is_none() {
        return One::No;
    }
    let mut params = vec![("what", json!(what))];
    if list.iter().any(|w| paint(&w.norm)) {
        params.push(("where", json!("paint")));
    } else if list.iter().any(|w| screen(&w.norm)) {
        params.push(("where", json!("screen")));
    }
    One::Is(command("draw_picture", &params))
}

fn one(text: &str) -> One {
    let list = words(text);
    if list.is_empty() {
        return One::Pass;
    }
    if is_negated(&list) {
        return One::No;
    }
    if let done @ (One::Is(_) | One::No) = drawing(text, &list) {
        return done;
    }
    // Commands with their own free text or their own meaning of "off",
    // "start" and "close" stay with the keyword parser.
    if any(&list, &[
        "timer", "টাইমার", "reminder", "রিমাইন্ডার", "remind", "clipboard", "ক্লিপবোর্ড", "record",
        "recording", "রেকর্ড", "zip", "rename", "click", "ক্লিক", "scroll", "demo", "unlock", "আনলক",
        "press", "চাপো", "টিপো", "undo", "মনে",
    ]) {
        return One::Pass;
    }

    if let Some(c) = short_phrase(&list) {
        return One::Is(c);
    }
    for rule in [to_the_phone, search, play, close, go_to, resize, open] {
        match rule(text, &list) {
            One::Pass => {}
            done => return done,
        }
    }
    One::Pass
}

/// "send the latest pdf to my phone", "শেষ ছবিটা ফোনে পাঠাও".
fn to_the_phone(text: &str, list: &[Word]) -> One {
    let phone = |n: &str| {
        matches!(n, "phone" | "phone-এ" | "phone-e" | "phonee" | "mobile" | "mobile-এ" | "ফোন" | "ফোনে" | "মোবাইল" | "মোবাইলে" | "fone")
    };
    let send = |n: &str| {
        matches!(n, "send" | "transfer" | "share" | "পাঠাও" | "পাঠান" | "পাঠিয়ে" | "সেন্ড" | "pathao" | "pathiye" | "pathaw")
    };
    if !list.iter().any(|w| phone(&w.norm)) || !list.iter().any(|w| send(&w.norm)) {
        return One::Pass;
    }
    // A message is no file, and a phone number is no phone.
    if any(list, &["number", "numbers", "নম্বর", "নাম্বার", "নম্বরটা", "নাম্বারটা", "message", "sms", "text", "notification", "whatsapp", "messenger", "মেসেজ", "এসএমএস", "email", "mail"]) {
        return One::Pass;
    }
    let kept: Vec<&Word> = list
        .iter()
        .filter(|w| {
            let n = w.norm.as_str();
            !(phone(n) || send(n) || is_helper(n)
                || matches!(n, "to" | "my" | "the" | "please" | "প্লিজ" | "আমার" | "amar" | "এ" | "e" | "te" | "তে" | "একটু" | "ta" | "টা" | "টি"))
        })
        .collect();
    if kept.is_empty() {
        return One::Pass;
    }
    // A file is named in a few words. More is a job with several steps.
    if kept.len() > 9 {
        return One::No;
    }
    One::Is(command("send_file", &[("query", json!(raw_words(text, &kept)))]))
}

/// Whole phrases that mean one thing.
fn short_phrase(list: &[Word]) -> Option<ParsedCommand> {
    let kept: Vec<&str> = list
        .iter()
        .map(|w| w.norm.as_str())
        .filter(|n| !is_filler(n) || *n == "up")
        .filter(|n| !matches!(*n, "it" | "this" | "এটা"))
        .collect();
    let key = |keys: &str| Some(command("key_press", &[("keys", json!(keys))]));
    let media = || Some(command("media_control", &[("action", json!("play_pause"))]));
    match kept.join(" ").as_str() {
        "save" | "সেভ" | "save file" | "ফাইল save" | "file save" | "save document" => return key("ctrl+s"),
        "new window" | "নতুন window" | "নতুন উইন্ডো" => return key("ctrl+n"),
        "full screen" | "fullscreen" | "ফুল স্ক্রিন" => return key("f11"),
        "back" | "পেছনে" | "ফিরে যাও" => return Some(command("browser_back", &[])),
        "forward" => return Some(command("browser_forward", &[])),
        "tab change" | "change tab" | "switch tab" | "tab switch" => return Some(command("next_tab", &[])),
        "what can you do" | "কি পারো" | "কী পারো" => return Some(command("help", &[])),
        "desktop দেখাও" | "ডেস্কটপ দেখাও" | "go to desktop" | "desktop যাও" | "ডেস্কটপ যাও" => {
            return Some(command("show_desktop", &[]))
        }
        "louder" | "turn up" => return Some(command("volume", &[("action", json!("up"))])),
        "quieter" | "turn down" => return Some(command("volume", &[("action", json!("down"))])),
        "pause" | "play" | "resume" | "unpause" | "play pause" | "pause play" | "play/pause" => return media(),
        "বাড়াও" | "বাড়িয়ে" => return Some(command("repeat_last", &[("direction", json!("more"))])),
        "কমিয়ে" => return Some(command("repeat_last", &[("direction", json!("less"))])),
        "sound off" | "volume off" | "শব্দ off" | "আওয়াজ off" | "সাউন্ড off" | "সাউন্ড বন্ধ" | "sound বন্ধ" => {
            return Some(command("volume", &[("action", json!("mute"))]))
        }
        "sound on" | "volume on" | "শব্দ on" | "আওয়াজ on" | "সাউন্ড on" | "সাউন্ড চালু" | "sound চালু" => {
            return Some(command("volume", &[("action", json!("unmute"))]))
        }
        _ => {}
    }
    // "gaan bondho koro", "pause the video", "music chalao".
    let verb = |n: &&str| {
        matches!(*n, "play" | "pause" | "resume" | "stop" | "থামাও" | "থামো" | "বন্ধ" | "চালাও" | "চালু" | "চালিয়ে" | "close" | "off")
    };
    if kept.len() >= 2 && kept.iter().any(verb)
        && kept.iter().any(|n| MUSIC.contains(n))
        && kept.iter().all(|n| verb(n) || MUSIC.contains(n))
    {
        return media();
    }
    // "turn off the computer", "pc off koro".
    let machine = |n: &&str| {
        matches!(*n, "pc" | "পিসি" | "computer" | "কম্পিউটার" | "laptop" | "ল্যাপটপ")
    };
    let power = |n: &&str| matches!(*n, "off" | "turn" | "power" | "switch" | "বন্ধ" | "shut" | "down" | "shutdown");
    if kept.iter().any(machine) && kept.iter().any(|n| matches!(*n, "off" | "বন্ধ" | "shutdown"))
        && kept.iter().all(|n| machine(n) || power(n))
    {
        return Some(command("shutdown_pc", &[]));
    }
    // "sob window minimize koro".
    if kept.contains(&"minimize") && kept.iter().any(|n| matches!(*n, "সব" | "all" | "everything"))
        && kept.iter().all(|n| matches!(*n, "minimize" | "সব" | "all" | "everything" | "window" | "windows" | "উইন্ডো"))
    {
        return Some(command("show_desktop", &[]));
    }
    // "5 minute por bolo": a reminder without the word.
    if let Some(at) = kept.iter().position(|n| matches!(*n, "পর" | "পরে" | "por" | "pore" | "alarm")) {
        let told = kept[at + 1..].iter().all(|n| {
            matches!(*n, "বলো" | "bolo" | "জানাও" | "janao" | "ডাকো" | "dako" | "মনে" | "alarm" | "আমাকে" | "amake")
        });
        if told && (at + 1 < kept.len() || kept[at] == "alarm") {
            if let Some(seconds) = parser::duration_seconds(&kept[..at].join(" ")) {
                if seconds <= 7 * 24 * 3600 {
                    return Some(command("timer_set", &[("seconds", json!(seconds))]));
                }
            }
        }
    }
    None
}

fn search(text: &str, list: &[Word]) -> One {
    let is_search = |n: &str| {
        matches!(n, "search" | "find" | "খোঁজো" | "খুঁজো" | "খুঁজে" | "সার্চ" | "serch" | "sarch")
    };
    let verb = list.iter().position(|w| is_search(&w.norm));
    let named = |set: &[&str]| list.iter().any(|w| set.contains(&w.norm.as_str()));
    // "google weather dhaka": the site is the verb.
    let site_first = list.len() > 1
        && (GOOGLE.contains(&list[0].norm.as_str()) || YOUTUBE.contains(&list[0].norm.as_str()))
        && !list.iter().any(|w| is_open(&w.norm) || is_close(&w.norm))
        && !matches!(
            list[1].norm.as_str(),
            "chrome" | "ক্রোম" | "drive" | "maps" | "map" | "docs" | "photos" | "earth" | "meet" | "play"
                | "যাও" | "দেখাও" | "এ" | "e" | "te" | "minimize" | "maximize" | "pause"
        )
        && !list[0].at;
    if verb.is_none() && !site_first {
        return One::Pass;
    }
    if any(list, &["page", "পেজ", "পেজে", "page-এ"]) {
        return One::Pass;
    }
    if let Some(verb) = verb {
        // "open youtube and search x" is two steps.
        if list[..verb].iter().any(|w| is_open(&w.norm) || is_close(&w.norm)) {
            return One::No;
        }
    }
    let youtube = named(YOUTUBE);
    let google = named(GOOGLE) || named(&["web", "internet", "online", "net", "ইন্টারনেট", "নেটে", "নেট"]);
    let file_word = |n: &str| {
        matches!(n, "file" | "ফাইল" | "ফাইলটা" | "ফাইলটি" | "নামে" | "নামের" | "name" | "named")
    };
    let mut query: Vec<&Word> = Vec::new();
    for (i, w) in list.iter().enumerate() {
        let n = w.norm.as_str();
        let engine = YOUTUBE.contains(&n) || GOOGLE.contains(&n)
            || matches!(n, "web" | "internet" | "online" | "net" | "ইন্টারনেট" | "নেটে" | "নেট");
        let before_engine = list.get(i + 1).is_some_and(|next| {
            YOUTUBE.contains(&next.norm.as_str()) || GOOGLE.contains(&next.norm.as_str())
                || matches!(next.norm.as_str(), "the" | "web" | "internet" | "net")
        });
        let joins = matches!(n, "on" | "in" | "from") && before_engine
            || matches!(n, "এ" | "e" | "te" | "তে")
            || n == "the" && list.get(i + 1).is_some_and(|x| matches!(x.norm.as_str(), "web" | "internet" | "net"))
            || matches!(n, "for") && query.is_empty()
            || matches!(n, "বের" | "please" | "প্লিজ" | "একটু" | "তো" | "আমার" | "my" | "টা" | "টি") ;
        let own_verb = Some(i) == verb || is_helper(n) && !query_needs_helper(list, i);
        if !(engine || joins || own_verb) {
            query.push(w);
        }
    }
    if query.is_empty() {
        return if youtube { One::Is(open_target("youtube")) }
            else if google { One::Is(open_target("google")) }
            else { One::No };
    }
    if youtube {
        return One::Is(web_search(true, &raw_words(text, &query)));
    }
    if google || site_first {
        return One::Is(web_search(false, &raw_words(text, &query)));
    }
    let filey = query.iter().any(|w| file_word(&w.norm) || w.norm.contains('.'));
    let webby = query.iter().any(|w| {
        MUSIC.contains(&w.norm.as_str())
            || matches!(w.norm.as_str(), "weather" | "news" | "price" | "how" | "what" | "who" | "where"
                | "when" | "why" | "best" | "near" | "movie" | "আবহাওয়া" | "খবর" | "দাম" | "কী" | "কি" | "কীভাবে")
    });
    // "search X" with a few words is a question for the web; "find X"
    // and one word alone look for a file on this PC.
    let asks_web = verb.is_some_and(|v| matches!(list[v].norm.as_str(), "search" | "সার্চ" | "serch" | "sarch"))
        && query.len() >= 2
        && !query.iter().any(|w| {
            matches!(w.norm.as_str(), "report" | "invoice" | "document" | "pdf" | "excel" | "docx" | "folder" | "রিপোর্ট")
                || parser::known_folder_word(&w.norm)
        });
    if (webby || asks_web) && !filey {
        return One::Is(web_search(false, &raw_words(text, &query)));
    }
    // "find Rakib in Messenger": a person, not a file.
    let inside = |n: &str| {
        matches!(n, "messenger" | "মেসেঞ্জার" | "মেসেঞ্জারে" | "contacts" | "contact" | "inbox" | "ইনবক্স" | "ইনবক্সে" | "chat" | "চ্যাট")
            || parser::known_site(n).is_some()
    };
    if query.iter().any(|w| inside(&w.norm)) && !query.iter().any(|w| w.norm.contains('.')) {
        return One::No;
    }
    let mut query: Vec<&Word> = query.into_iter().filter(|w| !file_word(&w.norm)).collect();
    // "report in downloads": the usual folders are searched anyway.
    if let [.., joiner, place] = query.as_slice() {
        if matches!(joiner.norm.as_str(), "in" | "from" | "on") && parser::known_folder_word(&place.norm) {
            query.truncate(query.len() - 2);
        }
    }
    if query.is_empty() {
        return One::No;
    }
    One::Is(command("search_file", &[("query", json!(raw_words(text, &query).to_lowercase()))]))
}

/// "করো" inside a query is a word of it; next to the verb it is not.
fn query_needs_helper(list: &[Word], at: usize) -> bool {
    let near = |i: Option<usize>| {
        i.and_then(|i| list.get(i)).is_some_and(|w| {
            is_helper(&w.norm)
                || matches!(w.norm.as_str(), "search" | "find" | "খোঁজো" | "খুঁজো" | "খুঁজে" | "সার্চ" | "বের" | "serch" | "sarch")
        })
    };
    !(near(at.checked_sub(1)) || near(Some(at + 1)))
}

fn play(text: &str, list: &[Word]) -> One {
    let first_play = list[0].norm == "play";
    let youtube = any(list, YOUTUBE);
    let last_play = list.iter().any(|w| matches!(w.norm.as_str(), "চালাও" | "চালিয়ে" | "play" | "bajao" | "বাজাও"));
    let music = any(list, MUSIC);
    if !(first_play || (last_play && (youtube || music))) {
        return One::Pass;
    }
    let query: Vec<&Word> = list
        .iter()
        .enumerate()
        .filter(|(i, w)| {
            let n = w.norm.as_str();
            !(matches!(n, "play" | "চালাও" | "চালিয়ে" | "bajao" | "বাজাও" | "এ" | "e" | "te" | "তে" | "please" | "একটু" | "তো" | "টা" | "me")
                || is_helper(n)
                || YOUTUBE.contains(&n)
                || matches!(n, "on" | "in" | "from") && list.get(i + 1).is_some_and(|x| YOUTUBE.contains(&x.norm.as_str()) || matches!(x.norm.as_str(), "spotify")))
        })
        .map(|(_, w)| w)
        .collect();
    if query.iter().all(|w| MUSIC.contains(&w.norm.as_str())) {
        return if youtube { One::Is(open_target("youtube")) } else { One::Pass };
    }
    let name = join(&query);
    if known_app(&name) {
        return One::Is(open_target(&name));
    }
    if any(list, &["spotify"]) {
        return One::No;
    }
    One::Is(web_search(true, &raw_words(text, &query)))
}

/// Words that make "off / close / বন্ধ" mean something other than an app.
fn not_an_app(list: &[Word]) -> bool {
    any(list, &[
        "tab", "ট্যাব", "tabs", "pc", "পিসি", "computer", "কম্পিউটার", "laptop", "wifi", "wi-fi",
        "ওয়াইফাই", "bluetooth", "ব্লুটুথ", "dark", "ডার্ক", "volume", "sound", "শব্দ", "আওয়াজ", "সাউন্ড",
        "mute", "unmute", "brightness", "ব্রাইটনেস", "routine", "রুটিন", "notification", "button", "বাটন",
        "file", "ফাইল", "folder", "ফোল্ডার", "bin", "রিসাইকেল", "lock", "লক", "লকটা", "menu", "মেনু", "screen",
        "স্ক্রিন",
    ])
}

fn close(_text: &str, list: &[Word]) -> One {
    let has_close = list.iter().any(|w| is_close(&w.norm));
    let has_off = any(list, &["off"]);
    if !has_close && !has_off || not_an_app(list) {
        return One::Pass;
    }
    if list.iter().any(|w| is_open(&w.norm) || is_and(&w.norm)) {
        return One::No;
    }
    let left: Vec<&Word> = list
        .iter()
        .filter(|w| !is_filler(&w.norm) && !is_close(&w.norm))
        .filter(|w| !matches!(w.norm.as_str(), "off" | "turn" | "switch" | "down" | "out" | "of"))
        .collect();
    let window = |w: &&Word| {
        matches!(w.norm.as_str(), "window" | "উইন্ডো" | "this" | "it" | "that" | "এটা" | "এইটা" | "eita" | "current" | "ei" | "এই" | "one")
    };
    if left.iter().any(|w| matches!(w.norm.as_str(), "all" | "সব" | "everything" | "every")) {
        return One::No;
    }
    if !left.is_empty() && left.iter().all(window) {
        return One::Is(command("close_app", &[("name", json!("this window"))]));
    }
    let mut names: Vec<&Word> = left.into_iter().filter(|w| !window(w)).collect();
    if names.len() > 1 && matches!(names[names.len() - 1].norm.as_str(), "browser" | "ব্রাউজার") {
        names.pop();
    }
    if names.is_empty() || names.len() > 4 {
        return One::No;
    }
    let name = join(&names);
    if !has_close && !known_app(&name) {
        return One::Pass;
    }
    One::Is(command("close_app", &[("name", json!(name))]))
}

fn go_to(text: &str, list: &[Word]) -> One {
    let starts = |phrase: &[&str]| {
        list.len() > phrase.len() && list.iter().zip(phrase).all(|(w, p)| w.norm == *p)
    };
    let skip = [
        &["go", "to"][..], &["switch", "to"], &["take", "me", "to"], &["navigate", "to"], &["visit"],
        &["bring", "up"], &["show", "me"], &["show"], &["focus", "on"], &["focus"],
    ]
    .iter()
    .find(|p| starts(p))
    .map(|p| p.len());
    let goes = list.last().is_some_and(|_| any(list, &["যাও", "দেখাও", "switch"]));
    if skip.is_none() && !goes {
        return One::Pass;
    }
    let switch = any(list, &["switch", "focus", "bring"]);
    let left: Vec<&Word> = list[skip.unwrap_or(0)..]
        .iter()
        .filter(|w| !is_filler(&w.norm) && !matches!(w.norm.as_str(), "যাও" | "দেখাও" | "switch" | "website" | "site" | "window"))
        .collect();
    if left.is_empty() || left.len() > 4 {
        return One::Pass;
    }
    let name = join(&left);
    if let Some(site) = parser::known_site(&name) {
        return One::Is(command("open_url", &[("url", json!(site))]));
    }
    if left.len() == 1 {
        if let Some(url) = parser::find_url(&text[left[0].start..left[0].end].to_lowercase()) {
            return One::Is(command("open_url", &[("url", json!(url))]));
        }
        if matches!(name.as_str(), "desktop" | "ডেস্কটপ") {
            return One::Is(command("show_desktop", &[]));
        }
        if parser::known_folder_word(&name) {
            return One::Is(command("open_folder", &[("path", json!(name))]));
        }
    }
    if known_app(&name) {
        return One::Is(command("open_app", &[("name", json!(name)), ("switch", json!(true))]));
    }
    if switch && left.len() <= 3 && !any(list, &["tab", "ট্যাব"]) {
        return One::Is(command("open_app", &[("name", json!(name)), ("switch", json!(true))]));
    }
    One::Pass
}

/// "minimize chrome": that window, not the one in front.
fn resize(_text: &str, list: &[Word]) -> One {
    let name = if any(list, &["minimize", "মিনিমাইজ"]) {
        "minimize_window"
    } else if any(list, &["maximize", "ম্যাক্সিমাইজ"]) {
        "maximize_window"
    } else {
        return One::Pass;
    };
    let left: Vec<&Word> = list
        .iter()
        .filter(|w| !is_filler(&w.norm))
        .filter(|w| !matches!(w.norm.as_str(), "minimize" | "মিনিমাইজ" | "maximize" | "ম্যাক্সিমাইজ" | "window" | "উইন্ডো" | "this" | "it" | "এটা" | "current"))
        .collect();
    let app = join(&left);
    if app.is_empty() {
        One::Is(command(name, &[]))
    } else if known_app(&app) {
        One::Is(command(name, &[("name", json!(app))]))
    } else {
        One::No
    }
}

fn open(text: &str, list: &[Word]) -> One {
    if !list.iter().any(|w| is_open(&w.norm)) {
        return One::Pass;
    }
    if not_an_app(list)
        || any(list, &["settings", "সেটিংস", "task", "টাস্ক", "recycle", "game"])
        || text.contains(['/', '\\'])
        || list.iter().any(|w| parser::known_folder_word(&w.norm))
        || parser::find_url(&text.to_lowercase()).is_some()
    {
        return One::Pass;
    }
    if list.iter().any(|w| is_and(&w.norm) || is_write(&w.norm)) {
        return One::No;
    }
    // "open facebook in chrome".
    if let Some(at) = list.iter().position(|w| matches!(w.norm.as_str(), "in" | "with" | "using")) {
        let site = join(&content(&list[..at].iter().filter(|w| !is_open(&w.norm)).cloned().collect::<Vec<_>>()));
        let browser = join(&content(&list[at + 1..]));
        return match parser::known_site(&site) {
            Some(url) if BROWSERS.contains(&browser.as_str()) => {
                One::Is(command("open_url", &[("url", json!(url)), ("browser", json!(browser))]))
            }
            _ => One::No,
        };
    }
    // Typing slips of "open" only count as the verb once.
    let mut names: Vec<&Word> = list
        .iter()
        .filter(|w| !is_open(&w.norm) && !is_filler(&w.norm))
        .filter(|w| !matches!(w.norm.as_str(), "new" | "turn" | "on" | "website" | "site" | "ওয়েবসাইট"))
        .collect();
    if names.len() > 1 && matches!(names[names.len() - 1].norm.as_str(), "browser" | "ব্রাউজার") {
        names.pop();
    }
    names.retain(|w| !matches!(w.norm.as_str(), "na" | "না"));
    // "chrome e facebook kholo": that site in that browser.
    if let [a, b] = names.as_slice() {
        let pair = [(a, b), (b, a)].into_iter().find_map(|(browser, site)| {
            let url = parser::known_site(&site.norm)?;
            (browser.at && BROWSERS.contains(&browser.norm.as_str()) || {
                BROWSERS.contains(&browser.norm.as_str())
                    && list.iter().any(|w| matches!(w.norm.as_str(), "এ" | "e" | "te" | "তে"))
            })
            .then(|| (browser.norm.clone(), url))
        });
        if let Some((browser, url)) = pair {
            return One::Is(command("open_url", &[("url", json!(url)), ("browser", json!(browser))]));
        }
    }
    if names.is_empty() {
        return One::Pass; // "খোলো" alone is the unlock question.
    }
    if names.len() > 3 {
        return One::No;
    }
    One::Is(open_target(&join(&names)))
}

// ---------------- several steps -------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Joint {
    /// "then", "তারপর": always a new step.
    Then,
    /// "and", ",", "খুলে": a new step only if what follows is one.
    Maybe,
}

/// Cut a sentence where a new step can start.
fn pieces(text: &str) -> Vec<(Joint, &str)> {
    let list = words(text);
    let mut out: Vec<(Joint, &str)> = Vec::new();
    let mut from: Option<usize> = None;
    let mut joint = Joint::Then;
    let mut end = 0;
    let mut cut = |from: &mut Option<usize>, end: usize, joint: Joint| {
        if let Some(start) = from.take() {
            out.push((joint, text[start..end].trim()));
        }
    };
    for (i, w) in list.iter().enumerate() {
        if is_then(&w.norm) || is_and(&w.norm) {
            let had = from.is_some();
            cut(&mut from, end, joint);
            joint = match (is_then(&w.norm), had) {
                (true, _) => Joint::Then,
                (false, true) => Joint::Maybe,
                (false, false) => joint,
            };
            continue;
        }
        from.get_or_insert(w.start);
        end = w.end;
        let next = list.get(i + 1).map(|n| n.norm.as_str());
        // "chrome খুলে youtube-এ যাও": having opened, …
        let having = matches!(w.norm.as_str(), "খুলে" | "করে" | "লিখে" | "likhe")
            && i > 0
            && next.is_some_and(|n| !is_helper(n) && !matches!(n, "বের" | "তো" | "please"));
        if (w.stop || having) && next.is_some() {
            cut(&mut from, end, joint);
            joint = Joint::Maybe;
        }
    }
    cut(&mut from, end, joint);
    out
}

/// Is this command clear enough to end a typed text for? "write bread
/// and butter" and "write copy and paste" stay one text.
fn is_solid(c: &ParsedCommand, text: &str) -> bool {
    let name = c.params.get("name").and_then(|v| v.as_str()).unwrap_or("");
    match c.command.as_str() {
        "open_app" | "close_app" => known_app(name) || name == "this window",
        "type_text" | "search_file" | "ping" | "help" | "repeat_last" | "vision_click" => false,
        _ => words(text).len() >= 2 || matches!(text.to_lowercase().as_str(), "save" | "সেভ"),
    }
}

/// Read pieces from `at` on, joining neighbours back together when a
/// cut turns out to be inside a sentence. `None` if any part is unknown.
fn solve(text: &str, parts: &[(Joint, &str)], at: usize, before: Option<&ParsedCommand>) -> Option<Vec<ParsedCommand>> {
    if at == parts.len() {
        return Some(Vec::new());
    }
    let start = parts[at].1.as_ptr() as usize - text.as_ptr() as usize;
    for upto in at..parts.len() {
        if upto > at && parts[upto].0 == Joint::Then {
            break;
        }
        let last = parts[upto].1;
        let end = last.as_ptr() as usize - text.as_ptr() as usize + last.len();
        let part = &text[start..end];
        let Some(mut found) = read_part(part, before) else { continue };
        // Put back together, two jobs must not become one command: the
        // other one would be lost without a word.
        if upto > at && !found.iter().any(|c| own_words(&c.command)) {
            let jobs = parts[at..=upto].iter().filter(|(_, piece)| {
                deeds(&words(piece)) > 0 || read_part(piece, before).is_some()
            });
            if jobs.count() > found.len() {
                continue;
            }
            // "volume কমাও" has no name in it that the other words
            // could belong to, so they ask for something of their own.
            let named = found.iter().any(|c| {
                // An app called "Tom and Jerry" is one word more.
                c.command.starts_with("create_") || c.params.contains_key("path") || c.params.contains_key("query")
                    || c.params.contains_key("url") || c.params.contains_key("what")
            });
            let more = parts[at..=upto].iter()
                .filter(|(_, piece)| read_part(piece, before).is_none())
                .any(|(_, piece)| content(&words(piece)).len() > 1);
            if !named && more {
                continue;
            }
        }
        if parts[at].0 == Joint::Maybe
            && before.is_some_and(|b| matches!(b.command.as_str(), "type_text" | "timer_set" | "search_file"))
            && !found.first().is_some_and(|c| is_solid(c, part))
        {
            continue;
        }
        let last_command = found.last().cloned();
        if let Some(rest) = solve(text, parts, upto + 1, last_command.as_ref()) {
            found.extend(rest);
            return Some(found);
        }
    }
    None
}

fn read_part(part: &str, before: Option<&ParsedCommand>) -> Option<Vec<ParsedCommand>> {
    // "close chrome and notepad": the second app gets the same verb.
    if before.is_some_and(|b| b.command == "close_app") {
        let name = join(&content(&words(part)));
        if known_app(&name) && !words(part).iter().any(|w| is_open(&w.norm)) {
            return Some(vec![command("close_app", &[("name", json!(name))])]);
        }
    }
    match read_one(part) {
        Reading::Run(found) => Some(found),
        _ => None,
    }
}

/// Join steps that belong together: a search after opening YouTube is
/// a YouTube search; a site after opening Chrome opens in Chrome.
fn tidy(steps: Vec<ParsedCommand>) -> Vec<ParsedCommand> {
    let mut out: Vec<ParsedCommand> = Vec::new();
    for mut step in steps {
        let last = out.last().cloned();
        let url_of = |c: &ParsedCommand| c.params.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let opened = last.as_ref().and_then(|c| {
            let name = c.params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            (c.command == "open_app" && BROWSERS.contains(&name)).then(|| name.to_string())
        });
        let google_query = url_of(&step).strip_prefix(GOOGLE_SEARCH).map(str::to_string);
        if let Some(query) = google_query {
            let site = last.as_ref().filter(|c| c.command == "open_url").map(url_of).unwrap_or_default();
            if site == "https://www.youtube.com" {
                step.params.insert("url".into(), json!(format!("{YOUTUBE_SEARCH}{query}")));
                out.pop();
            } else if site == "https://www.google.com" {
                out.pop();
            }
        }
        if step.command == "search_file" {
            let query = step.params.get("query").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let site = last.as_ref().filter(|c| c.command == "open_url").map(url_of).unwrap_or_default();
            if site.contains("youtube.com") {
                step = web_search(true, &query);
                if let Some(b) = last.as_ref().and_then(|c| c.params.get("browser")).cloned() {
                    step.params.insert("browser".into(), b);
                }
                out.pop();
            } else if site.contains("google.com") {
                step = web_search(false, &query);
                out.pop();
            } else if opened.is_some() {
                step = web_search(false, &query);
            }
        }
        // "open Paint and draw a cat": draw_picture opens it itself, and
        // waits until it is there.
        if step.command == "draw_picture" && !step.params.contains_key("where") {
            let name = last.as_ref().filter(|c| c.command == "open_app").and_then(|c| c.params.get("name")).and_then(|v| v.as_str());
            if name.and_then(resolve_known_app).is_some_and(|a| a.app.canonical.eq_ignore_ascii_case("paint")) {
                step.params.insert("where".into(), json!("paint"));
                out.pop();
            }
        }
        if step.command == "open_url" {
            if let Some(browser) = opened {
                if !matches!(browser.as_str(), "browser" | "ব্রাউজার") {
                    step.params.insert("browser".into(), json!(browser));
                }
                out.pop();
            }
        }
        out.push(step);
    }
    out
}

// ---------------- entry points ---------------------------------------------------

/// "restart chrome": close it, then open it again.
fn restart_app(list: &[Word]) -> Option<Vec<ParsedCommand>> {
    let again = |w: &&Word| matches!(w.norm.as_str(), "restart" | "reopen" | "রিস্টার্ট");
    if !list.iter().any(|w| again(&w)) || is_negated(list) || not_an_app(list) {
        return None;
    }
    let name = join(&content(list).into_iter().filter(|w| !again(w)).collect::<Vec<_>>());
    known_app(&name).then(|| {
        vec![
            command("close_app", &[("name", json!(name))]),
            command("open_app", &[("name", json!(name))]),
        ]
    })
}

/// One step: typing, one command, or the keyword parser.
fn read_one(text: &str) -> Reading {
    match typing(text) {
        Some(Typing::Text { app, text }) => {
            let mut run = Vec::new();
            if let Some(app) = app {
                run.push(command("open_app", &[("name", json!(app)), ("switch", json!(true))]));
            }
            run.push(command("type_text", &[("text", json!(text))]));
            return Reading::Run(run);
        }
        Some(Typing::MakeItUp) => return Reading::Unknown,
        Some(Typing::NothingToType) => return Reading::Ask(Missing::TextToType),
        None => {}
    }
    let asked = polite(text);
    // "What is open?" asks. It names nothing to open.
    let said = words(asked);
    let asks = said.first().is_some_and(|w| {
        matches!(w.norm.as_str(), "what" | "whats" | "what's" | "which" | "why" | "how" | "who" | "কী" | "কি" | "কোন" | "কেন" | "কে" | "কীভাবে")
    });
    if asks && said.iter().any(|w| is_open(&w.norm) || matches!(w.norm.as_str(), "open" | "opened" | "খোলা")) {
        return Reading::Unknown;
    }
    // Nobody says one built-in command in that many words. A word or two
    // that look like one ("send", "open") stand for something else here.
    let own_text = ["remind", "reminder", "রিমাইন্ডার", "timer", "টাইমার", "clipboard", "ক্লিপবোর্ড", "মনে"];
    if said.len() > MOST_WORDS && !any(&said, &own_text) {
        return Reading::Unknown;
    }
    // Finding a number and sending it on: no file is meant.
    let number = ["number", "numbers", "নম্বর", "নাম্বার", "নম্বরটা", "নাম্বারটা"];
    if any(&said, &number) && any(&said, &["send", "পাঠাও", "পাঠান", "পাঠিয়ে", "pathao", "pathiye"]) {
        return Reading::Unknown;
    }
    if let Some(found) = restart_app(&words(asked)) {
        return Reading::Run(found);
    }
    let found = match one(asked) {
        One::Is(c) => Some(c),
        One::No => None,
        One::Pass => parser::parse_keywords(asked),
    };
    if let Some(c) = found {
        return if swallows_a_job(&c, &words(asked)) { Reading::Unknown } else { Reading::Run(vec![c]) };
    }
    let list = words(asked);
    let left = content(&list);
    if let [only] = left.as_slice() {
        if is_close(&only.norm) {
            return Reading::Ask(Missing::AppToClose);
        }
        if is_open(&only.norm) {
            return Reading::Ask(Missing::AppToOpen);
        }
    }
    Reading::Unknown
}

/// Words that do something, so each of them is a job of its own.
fn is_deed(n: &str) -> bool {
    is_open(n) || is_close(n) || is_write(n)
        || matches!(
            n,
            "বানাও" | "বানিয়ে" | "বানান" | "তৈরি" | "create" | "make" | "banao" | "baniye" | "banan" | "toiri"
                | "যাও" | "গিয়ে" | "giye" | "go" | "ঢুকে" | "ঢোকো" | "ঢুকো" | "dhuke" | "dhoko" | "dhuko"
                | "send" | "পাঠাও" | "পাঠান" | "পাঠিয়ে" | "সেন্ড" | "pathao" | "pathan" | "pathiye" | "message"
                | "find" | "search" | "খোঁজো" | "খুঁজো" | "খুঁজে" | "সার্চ" | "save" | "সেভ" | "click" | "ক্লিক"
                | "copy" | "কপি" | "delete" | "ডিলিট" | "মুছো" | "মুছে" | "muche" | "download" | "upload" | "আপলোড"
                | "reply" | "রিপ্লাই" | "post" | "পোস্ট"
        )
}

/// "Work folder খোলো, ভিতরে একটা file বানাও": one command was found, but
/// the sentence asks for more than one thing, so the rest of it would
/// end up in a name and be lost. The AI does such a job whole.
fn swallows_a_job(found: &ParsedCommand, list: &[Word]) -> bool {
    let asks_the_web = found.params.get("url").and_then(|v| v.as_str())
        .is_some_and(|url| url.starts_with(YOUTUBE_SEARCH) || url.starts_with(GOOGLE_SEARCH));
    match found.command.as_str() {
        name if own_words(name) => return false,
        // "search how to open a bank account" is one search; "search
        // Rahim and send him hello" is not.
        _ if asks_the_web => {
            return list.iter().position(|w| is_and(&w.norm)).is_some_and(|at| list[at..].iter().any(|w| is_deed(&w.norm)));
        }
        _ => {}
    }
    // "screenshot নাও volume কমাও": two things, each with its own words.
    let themes: [&[&str]; 4] = [
        &["screenshot", "স্ক্রিনশট"],
        &["volume", "sound", "শব্দ", "আওয়াজ", "সাউন্ড", "mute"],
        &["brightness", "ব্রাইটনেস"],
        &["folder", "ফোল্ডার", "ফোল্ডারটা", "file", "ফাইল"],
    ];
    // "screenshot folder খোলো" names a folder, nothing else is asked.
    let just_open = found.command == "open_folder"
        && !any(list, &["নাও", "take", "কমাও", "কমিয়ে", "বাড়াও", "বাড়িয়ে", "turn", "up", "down"]);
    if !just_open && themes.iter().filter(|theme| any(list, theme)).count() > 1 {
        return true;
    }
    if matches!(found.command.as_str(), "screenshot" | "volume" | "brightness" | "media_control" | "system_info" | "disk_space" | "battery_status")
        && list.iter().any(|w| is_making(&w.norm))
    {
        return true;
    }
    // "copy all pictures into the new folder" opens nothing.
    if found.command == "open_folder"
        && list.iter().any(|w| is_deed(&w.norm) && !is_open(&w.norm)
            && !matches!(w.norm.as_str(), "যাও" | "গিয়ে" | "giye" | "go" | "ঢুকে" | "ঢোকো" | "ঢুকো" | "dhuke" | "dhoko" | "dhuko" | "download"))
    {
        return true;
    }
    deeds(list) > 1
}

/// Their text is the user's own and may hold any word.
fn own_words(command: &str) -> bool {
    matches!(
        command,
        "type_text" | "clipboard_set" | "timer_set" | "click_path" | "vision_click" | "help" | "routine_enable"
            | "routine_disable" | "find_in_page"
    )
}

/// Words for a new thing or a message: never part of "volume কমাও".
fn is_making(n: &str) -> bool {
    matches!(
        n,
        "বানাও" | "বানিয়ে" | "বানান" | "তৈরি" | "create" | "banao" | "baniye" | "banan" | "toiri"
            | "send" | "পাঠাও" | "পাঠান" | "পাঠিয়ে" | "সেন্ড" | "pathao" | "pathan" | "pathiye"
    )
}

/// How many things the words ask for. Side by side they are one:
/// "open start menu", "খুলে দাও", "খুঁজে বের করো".
fn deeds(list: &[Word]) -> usize {
    let mut deeds = 0;
    let mut before = false;
    for (i, w) in list.iter().enumerate() {
        // "download করা PDF" and "download folder" tell which one.
        let tells_which = list.get(i + 1).is_some_and(|next| {
            matches!(next.norm.as_str(), "করা" | "kora") || w.norm == "download" && next.norm.starts_with(['f', 'ফ'])
        });
        if is_deed(&w.norm) && !tells_which {
            deeds += usize::from(!before);
            before = true;
        } else if !is_filler(&w.norm) {
            before = false;
        }
    }
    deeds
}

const MOST_WORDS: usize = 24;

/// Understand one sentence.
pub fn read(text: &str) -> Reading {
    let text = text.trim();
    if text.is_empty() {
        return Reading::Unknown;
    }
    if let Some(on) = power(text) {
        return Reading::Run(vec![command(if on { "saydesk_on" } else { "saydesk_off" }, &[])]);
    }
    if let Some(path) = menu_path(text) {
        return Reading::Run(vec![path]);
    }
    let parts = pieces(text);
    if parts.len() > 1 && parts.len() <= 8 && !words(text).iter().any(|w| matches!(w.norm.as_str(), "don't" | "dont" | "না")) {
        if let Some(found) = solve(text, &parts, 0, None) {
            let steps = tidy(found);
            if !steps.is_empty() {
                return Reading::Run(steps);
            }
        }
        // "then" always means another step; one of them is unknown.
        if parts[1..].iter().any(|(joint, _)| *joint == Joint::Then) {
            return Reading::Unknown;
        }
    }
    read_one(text)
}

/// "play X": the built-in answer is a search page; a connected AI can
/// really start the song, so it goes first when there is one.
pub fn better_with_ai(text: &str) -> bool {
    match read(text) {
        Reading::Run(steps) => steps.last().is_some_and(|c| {
            c.params.get("url").and_then(|v| v.as_str()).is_some_and(|u| u.contains("youtube.com"))
                && words(text).iter().any(|w| {
                    matches!(w.norm.as_str(), "play" | "চালাও" | "চালিয়ে" | "বাজাও" | "bajao")
                })
        }),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Many jobs in one sentence, put together in every order: either
    /// each of them becomes its own command, or the AI gets the whole.
    /// No job may ever end up inside the name of another one.
    #[test]
    fn no_job_gets_lost_in_a_name() {
        // What is said, and the command it is when said alone.
        let bangla: &[(&str, &[&str])] = &[
            ("Work ফোল্ডারটা ওপেন করো", &["open_folder"]),
            ("তার ভিতরে আজকের কাজ নামে একটা নতুন ফাইল বানাও", &[]),
            ("ক্রোম ওপেন করো", &["open_app", "open_url"]),
            ("ফেসবুকে যাও", &["open_url"]),
            ("মেসেঞ্জারে ঢুকে রাকিব হাসানকে খুঁজে বের করো", &[]),
            ("তাকে সালাম আলাইকুম পাঠিয়ে দাও", &[]),
            ("screenshot নাও", &["screenshot"]),
            ("volume কমাও", &["volume"]),
        ];
        let english: &[(&str, &[&str])] = &[
            ("open the Work folder", &["open_folder"]),
            ("make a new file called plan in it", &[]),
            ("open chrome", &["open_app", "open_url"]),
            ("go to facebook", &["open_url"]),
            ("find Rakib Hasan in messenger", &[]),
            ("send him a salam", &[]),
            ("take a screenshot", &["screenshot"]),
            ("turn down the volume", &["volume"]),
        ];
        let banglish: &[(&str, &[&str])] = &[
            ("work folder ta kholo", &["open_folder"]),
            ("tar vitore ajker kaj name ekta file banao", &[]),
            ("chrome kholo", &["open_app", "open_url"]),
            ("facebook e jao", &["open_url"]),
            ("messenger e dhuke rakib hasan ke khuje ber koro", &[]),
            ("take salam pathiye dao", &[]),
            ("screenshot nao", &["screenshot"]),
            ("volume komao", &["volume"]),
        ];
        let joints: &[&str] = &[", ", " তারপর ", ", তারপর ", " আর ", " then ", ", then ", " and ", " tarpor ", "। ", " "];
        let mut wrong = Vec::new();
        let mut looked = 0;
        for jobs in [bangla, english, banglish] {
            for a in jobs {
                for b in jobs {
                    for c in jobs {
                        if a.0 == b.0 || b.0 == c.0 || a.0 == c.0 {
                            continue;
                        }
                        for joint in joints {
                            looked += 1;
                            let said = [a.0, b.0, c.0].join(joint);
                            let Reading::Run(steps) = read(&said) else { continue };
                            // Chrome and a site in it are one command.
                            let hard = [a, b, c].iter().filter(|job| job.1.is_empty()).count();
                            let all = steps.len() == 3
                                || steps.len() == 2 && steps.iter().any(|s| s.params.contains_key("browser"));
                            if hard > 0 || !all {
                                wrong.push(format!("{said} => {steps:?}"));
                            }
                        }
                    }
                }
            }
        }
        assert!(looked > 9000);
        assert!(wrong.is_empty(), "{} of {looked} wrong:\n{}", wrong.len(), wrong.iter().step_by(1 + wrong.len() / 40).cloned().collect::<Vec<_>>().join("\n"));
    }

    fn runs(text: &str) -> Vec<(String, Value)> {
        match read(text) {
            Reading::Run(steps) => steps.into_iter().map(|s| (s.command, Value::Object(s.params))).collect(),
            other => panic!("{text}: {other:?}"),
        }
    }

    /// Six jobs at once, one of them only for the AI: it gets them all.
    #[test]
    fn six_jobs_at_once_stay_together() {
        let hard = [
            "ভিতরে হিসাব নামে একটা ফাইল বানাও", "রাকিব ভাইকে সালাম পাঠাও", "মেসেঞ্জারে ঢুকে রাকিবকে খোঁজো",
            "send Rakib a message", "create a file called plan in it", "reply to the last mail", "Karim-কে লিখে পাঠাও আমি আসছি",
            "rakib bhai ke salam dao messenger e", "upload the photo to facebook", "সব ছবি নতুন ফোল্ডারে কপি করো",
        ];
        let easy = [
            "chrome খোলো", "youtube-এ যাও", "volume কমাও", "screenshot নাও", "Work folder খোলো", "open notepad", "go to gmail",
            "take a screenshot", "downloads folder kholo", "brightness বাড়াও", "close chrome", "নিচে scroll করো", "calculator ওপেন করো",
        ];
        let joints = [", ", " তারপর ", " আর ", " then ", ", and then ", "। ", " এরপর ", " and "];
        let mut seed = 7usize;
        let mut next = |most: usize| {
            seed = (seed * 1_103_515_245 + 12_345) % 2_147_483_648;
            seed / 65_536 % most
        };
        let mut wrong = Vec::new();
        for _ in 0..1_200 {
            let at = next(6);
            let mut said = String::new();
            for i in 0..6 {
                if i > 0 {
                    said.push_str(joints[next(joints.len())]);
                }
                said.push_str(if i == at { hard[next(hard.len())] } else { easy[next(easy.len())] });
            }
            if let Reading::Run(steps) = read(&said) {
                wrong.push(format!("{said} => {:?}", steps.iter().map(|s| format!("{} {:?}", s.command, s.params)).collect::<Vec<_>>()));
            }
        }
        assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.iter().step_by(1 + wrong.len() / 25).cloned().collect::<Vec<_>>().join("\n"));
    }

    #[test]
    fn saydesk_switches_itself_off_and_on() {
        for off in [
            "SayDesk stop", "saydesk বন্ধ হও", "SayDesk, বন্ধ হয়ে যাও।", "সেডেস্ক বন্ধ হও", "সে ডেস্ক বন্ধ করো", "বন্ধ হও", "Hey SayDesk, turn off",
            "close SayDesk", "saydesk bondho hou", "turn yourself off", "SayDesk অফ", "তুমি নিজে থেকে পুরোপুরি বন্ধ হয়ে যাও", "say desk stop.",
        ] {
            assert_eq!(power(off), Some(false), "{off}");
        }
        for on in ["SayDesk চালু হও", "open SayDesk", "Start SayDesk!", "ওপেন SayDesk", "স্টার্ট SayDesk", "saydesk chalu hou", "SayDesk on", "চালু হও", "say desk open"] {
            assert_eq!(power(on), Some(true), "{on}");
        }
        for other in [
            "stop", "বন্ধ করো", "close chrome", "open chrome", "গান বন্ধ করো", "SayDesk", "SayDesk stop the music", "wake up", "থামো",
            "SayDesk বন্ধ করো না", "pc বন্ধ করো", "open saydesk folder", "turn off the light", "start",
        ] {
            assert_eq!(power(other), None, "{other}");
        }
        assert_eq!(runs("SayDesk বন্ধ হও")[0].0, "saydesk_off");
        assert_eq!(runs("stop")[0].0, "stop");
    }

    #[test]
    fn a_path_through_menus_is_one_command() {
        assert_eq!(runs("File > Save as > PNG picture"), [("click_path".into(), json!({"path": ["File", "Save as", "PNG picture"]}))]);
        assert_eq!(runs("click View → Zoom → Zoom in এ ক্লিক করো")[0].1, json!({"path": ["View", "Zoom", "Zoom in"]}));
        assert!(!matches!(read("5 > 3"), Reading::Run(s) if s[0].command == "click_path"));
    }

    #[test]
    fn known_pictures_are_drawn_without_an_ai() {
        for (said, place) in [
            ("draw a cat", None), ("একটা বিড়াল আঁকো", None), ("স্ক্রিনে বিড়ালের অবয়ব আঁকো", Some("screen")),
            ("Paint-এ একটা বিড়ালের ছবি এঁকে দাও", Some("paint")), ("open paint and draw a house", Some("paint")),
            ("পেইন্ট খুলে একটা ফুল আঁকো", Some("paint")), ("paint e ekta biral ako", Some("paint")), ("draw a circle on the screen", Some("screen")),
        ] {
            let steps = runs(said);
            assert_eq!((steps.len(), steps[0].0.as_str()), (1, "draw_picture"), "{said}: {steps:?}");
            assert_eq!(steps[0].1["where"].as_str(), place, "{said}: {steps:?}");
        }
        for ai in ["draw a cat with a red hat", "একটা হাতি আঁকো", "draw a line under the title"] {
            assert_eq!(read(ai), Reading::Unknown, "{ai}");
        }
    }
}
