//! Two people with the same first name. "Send Rakib a salam", and the
//! list shows Rakib Hasan and Rakib Hossain: an AI sometimes asks and
//! sometimes takes the first one. A message to the wrong person cannot
//! be taken back, so here SayDesk sees it by itself and asks.

/// The sounds of a word that stay the same in Bangla and English
/// letters: "রাকিব" and "Rakib" are both "rkb".
fn sounds(word: &str) -> String {
    let mut out = String::new();
    // ড়, ঢ় and য় are written with one sign or with two.
    let word = word.to_lowercase().replace("\u{9a1}\u{9bc}", "র").replace("\u{9a2}\u{9bc}", "র")
        .replace("\u{9af}\u{9bc}", "").replace('\u{9df}', "");
    for c in word.chars() {
        let sound = match c {
            'k' | 'c' | 'q' | 'ক' | 'খ' => 'k',
            'g' | 'গ' | 'ঘ' => 'g',
            'j' | 'z' | 'জ' | 'ঝ' | 'য' => 'j',
            'চ' | 'ছ' => 'k',
            't' | 'ট' | 'ঠ' | 'ত' | 'থ' | 'ৎ' => 't',
            'd' | 'ড' | 'ঢ' | 'দ' | 'ধ' => 'd',
            'n' | 'ন' | 'ণ' | 'ং' | 'ঙ' | 'ঞ' => 'n',
            'p' | 'প' => 'p',
            'f' | 'ফ' => 'f',
            'b' | 'v' | 'ব' | 'ভ' => 'b',
            'm' | 'ম' => 'm',
            'r' | 'র' | '\u{9dc}' | '\u{9dd}' => 'r',
            'l' | 'ল' => 'l',
            's' | 'x' | 'শ' | 'ষ' | 'স' => 's',
            // Vowels, h and y come and go between the two spellings.
            _ => continue,
        };
        if !out.ends_with(sound) {
            out.push(sound);
        }
    }
    out
}

fn words(text: &str) -> Vec<&str> {
    text.split(|c: char| c.is_whitespace() || ",.;:!?।\"'()·|".contains(c)).filter(|w| !w.is_empty()).collect()
}

/// The sites the user named that are not in front. An AI that got stuck
/// looked for a person of Messenger in the Messages page of an office.
pub fn other_place(goal: &str, window: &str) -> String {
    const PLACES: &[(&str, &[&str], &str)] = &[
        ("Messenger", &["messenger", "মেসেঞ্জার", "ম্যাসেঞ্জার"], "https://www.messenger.com"),
        ("WhatsApp", &["whatsapp", "হোয়াটসঅ্যাপ", "হোয়াটসঅ্যাপ"], "https://web.whatsapp.com"),
        ("Gmail", &["gmail", "জিমেইল", "জিমেল"], "https://mail.google.com"),
        ("YouTube", &["youtube", "ইউটিউব"], "https://www.youtube.com"),
        ("Facebook", &["facebook", "ফেসবুক"], "https://www.facebook.com"),
        ("Telegram", &["telegram", "টেলিগ্রাম"], "https://web.telegram.org"),
    ];
    let (goal, window) = (goal.to_lowercase(), window.to_lowercase());
    let elsewhere: Vec<String> = PLACES
        .iter()
        .filter(|(name, words, _)| words.iter().any(|w| goal.contains(w)) && !window.contains(&name.to_lowercase()))
        .map(|(name, _, address)| format!("{name} ({address})"))
        .collect();
    if elsewhere.is_empty() {
        return String::new();
    }
    format!(" This window is not {}. If the part of the job you are at belongs there, open it with open_url first.", elsewhere.join(" and not "))
}

/// First and second name of a thing that can be a person in a list.
fn name_of(item: &str) -> Option<(String, String)> {
    const NOT_A_NAME: &[&str] = &[
        "message", "messages", "messenger", "chat", "chats", "new", "send", "search", "facebook", "whatsapp", "open", "the",
        "group", "mark", "all", "more", "see", "video", "audio", "photo", "file", "files", "order", "call", "voice", "my", "your",
        "add", "create", "view", "show", "go", "back", "settings", "account", "friend", "friends", "like", "reply", "delete",
    ];
    let parts = words(item);
    let (first, second) = (*parts.first()?, *parts.get(1)?);
    let person = |w: &str| {
        w.chars().next().is_some_and(|c| c.is_uppercase() || !c.is_ascii() && c.is_alphabetic())
            && !NOT_A_NAME.contains(&w.to_lowercase().as_str())
    };
    (person(first) && person(second)).then(|| (first.to_string(), second.to_string()))
}

/// The names to choose from when the user's words fit more than one
/// person of the list and the AI is about to press one of them.
pub fn which_one(goal: &str, pressed: &str, list: &[&str], window: &str) -> Option<Vec<String>> {
    let low = goal.to_lowercase();
    let for_a_person = [
        "send", "message", "tell", "write", "call", "reply", "পাঠা", "পাঠি", "মেসেজ", "জানা", "লেখো", "লিখো", "লিখে ", "কল ", "ফোন ",
        "বলো", "patha", "pathi", "janao", "likho", "lekho", "bolo", "সালাম", "salam",
    ];
    if !for_a_person.iter().any(|w| low.contains(w)) {
        return None;
    }
    let talks = |text: &str| {
        let text = text.to_lowercase();
        ["messag", "messenger", "chat", "inbox", "whatsapp", "telegram", "contact", "মেসে", "চ্যাট"].iter().any(|w| text.contains(w))
    };
    if !talks(window) && !list.iter().any(|name| talks(name)) {
        return None;
    }
    let (first, second) = name_of(pressed)?;
    let mut all = vec![format!("{first} {second}")];
    for other in list.iter().filter_map(|name| name_of(name)) {
        let whole = format!("{} {}", other.0, other.1);
        if other.0.eq_ignore_ascii_case(&first) && !all.iter().any(|name| name.eq_ignore_ascii_case(&whole)) {
            all.push(whole);
        }
    }
    let goal: Vec<String> = words(goal).into_iter().map(sounds).collect();
    // "রাকিবকে", "রাকিবের": the name and a Bangla ending. "send" is not
    // Hossain with one more letter.
    let said = |name: &str| {
        let name = sounds(name);
        name.len() >= 2
            && goal.iter().any(|word| word.strip_prefix(name.as_str()).is_some_and(|end| matches!(end, "" | "k" | "r" | "t" | "tk" | "rk")))
    };
    // A second name without sounds to compare ("Aha") proves nothing.
    (all.len() > 1 && said(&first) && !said(&second) && sounds(&second).len() >= 2).then(|| {
        all.truncate(5);
        all
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stuck_ai_hears_which_site_was_meant() {
        let hint = other_place("তারপর মেসেঞ্জারে Tanvir কে লিখে পাঠাও", "Messages - Office");
        assert!(hint.contains("https://www.messenger.com"), "{hint}");
        assert_eq!(other_place("মেসেঞ্জারে Tanvir কে লিখে পাঠাও", "Messenger | Facebook"), "");
        assert_eq!(other_place("write a letter", "Notepad"), "");
    }

    const CHATS: &[&str] = &[
        "Search Messenger", "Mamun Ahmed", "Rakib Hossain", "Sadia Islam", "Rakib Hasan", "Office Group", "Rakibul Islam", "Jahid Hasan",
        "Jahid Hasan Shuvo", "Message Requests", "Message Settings",
    ];

    #[test]
    fn two_people_with_one_name_are_asked_about() {
        for goal in [
            "মেসেঞ্জারে রাকিবকে সালাম আলাইকুম পাঠাও", "send Rakib a salam in messenger", "rakib bhai ke salam pathao", "রাকিব ভাইকে মেসেজ দাও আমি আসছি",
        ] {
            assert_eq!(
                which_one(goal, "Rakib Hossain", CHATS, "Messenger | Facebook"),
                Some(vec!["Rakib Hossain".to_string(), "Rakib Hasan".to_string()]),
                "{goal}"
            );
        }
        // The user said another one than the AI wants to press.
        assert!(which_one("send Jahid Karim a salam", "Jahid Hasan", &["Jahid Karim", "Jahid Hasan", "Chats"], "").is_some());
    }

    #[test]
    fn a_clear_name_is_not_asked_about() {
        for (goal, pressed) in [
            ("মেসেঞ্জারে রাকিব হাসানকে সালাম পাঠাও", "Rakib Hasan"),
            ("send Rakib Hasan a salam", "Rakib Hasan"),
            ("রাকিবুল ইসলামকে লেখো আমি আসছি", "Rakibul Islam"),
            ("Mamun-কে সালাম পাঠাও", "Mamun Ahmed"),
            ("Jahid Hasan ke pathao report ready", "Jahid Hasan"),
            ("open my message requests and send a reply", "Message Requests"),
            ("রাকিব কী লিখেছে দেখাও", "Rakib Hasan"),
        ] {
            assert_eq!(which_one(goal, pressed, CHATS, "Messenger"), None, "{goal}");
        }
        // No place where people are written to.
        assert_eq!(which_one("send the Report Final to Karim", "Report Final", &["Report Final", "Report Old"], "Work - File Explorer"), None);
    }

    #[test]
    fn both_alphabets_sound_the_same() {
        for (bangla, english) in [
            ("রাকিব", "Rakib"), ("হাসান", "Hasan"), ("সাদিয়া", "Sadia"), ("ইসলাম", "Islam"), ("মামুন", "Mamun"), ("জাহিদ", "Zahid"),
            ("নুসরাত", "Nusrat"), ("তানভীর", "Tanvir"), ("ফারহান", "Farhan"), ("কামরুল", "Kamrul"),
        ] {
            assert_eq!(sounds(bangla), sounds(english), "{english}");
        }
    }
}
