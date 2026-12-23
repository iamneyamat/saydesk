//! Which thing on the screen did the user mean? Pure matching between
//! the words the user said and the names Windows gives, so the rules
//! can be tested without a screen.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElementKind {
    Button,
    Link,
    Tab,
    Check,
    Item,
    Field,
    Slider,
    /// Windows, panes, whole pages: never the thing to click.
    Frame,
    Other,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    pub name: String,
    /// Left, top, width, height in screen pixels.
    pub rect: (i64, i64, i64, i64),
    pub kind: ElementKind,
}

/// Where to click, and what is there.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub x: i64,
    pub y: i64,
    pub name: String,
    pub button: bool,
}

impl From<&Element> for Found {
    fn from(e: &Element) -> Self {
        let (x, y) = e.center();
        Found { x, y, name: e.name.clone(), button: e.kind == ElementKind::Button }
    }
}

impl Element {
    pub fn center(&self) -> (i64, i64) {
        let (x, y, w, h) = self.rect;
        (x + w / 2, y + h / 2)
    }
    fn distance(&self, (px, py): (i64, i64)) -> f64 {
        let (x, y, w, h) = self.rect;
        let dx = (x - px).max(px - (x + w)).max(0);
        let dy = (y - py).max(py - (y + h)).max(0);
        ((dx * dx + dy * dy) as f64).sqrt()
    }
    fn area(&self) -> i64 {
        self.rect.2 * self.rect.3
    }
}

/// Words that say what kind of thing it is, not its name.
const KIND_WORDS: &[(&str, Option<ElementKind>)] = &[
    ("button", Some(ElementKind::Button)),
    ("বাটন", Some(ElementKind::Button)),
    ("বাটনে", Some(ElementKind::Button)),
    ("বোতাম", Some(ElementKind::Button)),
    ("link", Some(ElementKind::Link)),
    ("লিংক", Some(ElementKind::Link)),
    ("video", Some(ElementKind::Link)),
    ("ভিডিও", Some(ElementKind::Link)),
    ("ভিডিওতে", Some(ElementKind::Link)),
    ("tab", Some(ElementKind::Tab)),
    ("ট্যাব", Some(ElementKind::Tab)),
    ("box", Some(ElementKind::Field)),
    ("bar", Some(ElementKind::Field)),
    ("field", Some(ElementKind::Field)),
    ("বক্স", Some(ElementKind::Field)),
    ("slider", Some(ElementKind::Slider)),
    ("checkbox", Some(ElementKind::Check)),
    ("switch", Some(ElementKind::Button)),
    ("toggle", Some(ElementKind::Button)),
    ("icon", None),
    ("আইকন", None),
    ("option", None),
    ("অপশন", None),
    ("menu", None),
    ("মেনু", None),
    ("item", None),
    ("the", None),
    ("a", None),
    ("an", None),
    ("on", None),
    ("in", None),
    ("at", None),
    ("of", None),
    ("to", None),
    ("titled", None),
    ("named", None),
    ("called", None),
    ("labeled", None),
    ("result", None),
    ("click", None),
    ("ক্লিক", None),
];

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || ('\u{0980}'..='\u{09FF}').contains(&c)))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

fn same_word(said: &str, name: &str) -> bool {
    if said == name {
        return true;
    }
    let (a, b) = (said.chars().count(), name.chars().count());
    // "setting" / "settings", "notification" / "notifications".
    a.min(b) >= 4 && a.abs_diff(b) <= 2 && (name.starts_with(said) || said.starts_with(name))
}

/// 0 (nothing alike) to 1 (the same name).
fn likeness(said: &[String], name: &[String]) -> f64 {
    if said.is_empty() || name.is_empty() {
        return 0.0;
    }
    if said.concat() == name.concat() {
        return 1.0;
    }
    let hit = said.iter().filter(|s| name.iter().any(|n| same_word(s, n))).count();
    let covered = hit as f64 / said.len() as f64;
    let needed = if said.len() >= 4 { 0.75 } else { 1.0 };
    if covered < needed {
        return 0.0;
    }
    // Long names hold many words by chance; a short match in one of
    // those says little.
    covered * (0.6 + 0.35 * (hit as f64 / name.len() as f64).min(1.0))
}

/// The one element the words mean, or none when nothing fits or two
/// different things fit equally well.
pub fn best_match<'a>(
    target: &str,
    near: Option<(i64, i64)>,
    elements: &'a [Element],
) -> Option<&'a Element> {
    let all = words(target);
    let kind = all
        .iter()
        .find_map(|w| KIND_WORDS.iter().find(|(k, _)| k == w).and_then(|(_, kind)| *kind));
    let mut said: Vec<String> = all
        .iter()
        .filter(|w| !KIND_WORDS.iter().any(|(k, _)| k == *w))
        .cloned()
        .collect();
    if said.is_empty() {
        said = all;
    }
    let mut scored: Vec<(f64, &Element)> = elements
        .iter()
        .filter(|e| e.kind != ElementKind::Frame && e.rect.2 >= 4 && e.rect.3 >= 4)
        .filter_map(|e| {
            let mut score = likeness(&said, &words(&e.name));
            if score == 0.0 {
                return None;
            }
            if kind == Some(e.kind) {
                score += 0.05;
            } else if matches!(e.kind, ElementKind::Other) {
                // Plain text next to the real button.
                score -= 0.04;
            }
            if let Some(point) = near {
                let away = e.distance(point);
                score += if away <= 24.0 { 0.35 } else { -(away / 800.0) };
            }
            Some((score, e))
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.area().cmp(&b.1.area())));
    let (best, found) = *scored.first()?;
    if best < 0.6 {
        return None;
    }
    // A label inside its own button is the same place, not a rival.
    let rival = scored.iter().skip(1).take_while(|(s, _)| best - s < 0.03).any(|(_, e)| {
        e.distance(found.center()) > 12.0 && found.distance(e.center()) > 12.0
    });
    (!rival).then_some(found)
}

/// Two names of several words each, in the same script, without one word
/// in common: probably not the same thing. A one-word name says little
/// ("heart icon" is called "Like").
pub fn looks_different(target: &str, name: &str) -> bool {
    let said: Vec<String> = words(target)
        .into_iter()
        .filter(|w| !KIND_WORDS.iter().any(|(k, _)| k == w))
        .collect();
    let name = words(name);
    let latin = |list: &[String]| list.iter().any(|w| w.is_ascii());
    said.len() >= 2
        && name.len() >= 2
        && latin(&said) == latin(&name)
        && !said.iter().any(|s| name.iter().any(|n| same_word(s, n)))
}

/// Words that make a click worth a question first. Whole words only:
/// "Information" is not "format".
const RISKY_WORDS: &[&str] = &[
    "delete", "remove", "erase", "format", "uninstall", "send", "pay", "buy", "purchase",
    "checkout", "confirm", "submit", "overwrite", "replace", "logout", "discard", "empty",
    "reset", "transfer", "donate", "subscribe", "unsubscribe",
];
const RISKY_PARTS: &[&str] = &[
    "sign out", "log out", "clear all", "place order", "shut down", "restart now",
    "মুছে", "মুছুন", "ডিলিট", "পাঠাও", "পাঠান", "পেমেন্ট", "কিনুন",
];

/// Text goes on right after a word: does it need a space first?
/// Bangla signs ("ি", "্") belong to the word like letters do.
pub fn needs_space(before: Option<char>, text: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || ('\u{0980}'..='\u{09FF}').contains(&c);
    let starts_word = text.chars().next().is_some_and(word);
    starts_word && before.is_some_and(|c| word(c) || ".,;:!?।)%\"'".contains(c))
}

/// Would a person want to be asked before this is clicked? `button` is
/// known to be true for real buttons; the title of a video ("How to
/// send money") is long and is not one.
pub fn risky_name(name: &str, button: bool) -> bool {
    let list = words(name);
    if !button && list.len() > 4 && !list.iter().any(|w| w == "button" || w == "বাটন") {
        return false;
    }
    let text = name.to_lowercase();
    list.iter().any(|w| RISKY_WORDS.contains(&w.as_str()))
        || RISKY_PARTS.iter().any(|p| text.contains(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spoken_text_goes_on_as_a_new_word() {
        assert!(needs_space(Some('i'), "Rahim"));
        assert!(needs_space(Some('ি'), "তারপর"));
        assert!(needs_space(Some('।'), "আমি"));
        assert!(!needs_space(Some(' '), "আমি"));
        assert!(!needs_space(Some('\n'), "Dear"));
        assert!(!needs_space(Some('i'), ", yes"));
        assert!(!needs_space(Some('/'), "home"));
        assert!(!needs_space(None, "Dear"));
    }

    fn at(name: &str, kind: ElementKind, x: i64, y: i64) -> Element {
        Element { name: name.into(), rect: (x, y, 120, 30), kind }
    }

    #[test]
    fn a_thing_is_found_by_the_name_the_user_says() {
        let page = [
            at("YouTube", ElementKind::Frame, 0, 0),
            at("Home", ElementKind::Link, 0, 100),
            at("Shorts", ElementKind::Link, 0, 140),
            at("Learn Rust in 100 minutes 1 hour, 40 minutes", ElementKind::Link, 300, 100),
            at("Bangla song 2026 full album 45 minutes", ElementKind::Link, 300, 400),
            at("Bluetooth & devices", ElementKind::Item, 0, 200),
            at("Notifications", ElementKind::Button, 600, 10),
            at("গান শুনুন", ElementKind::Button, 600, 60),
        ];
        let name = |t: &str| best_match(t, None, &page).map(|e| e.name.as_str());
        assert_eq!(name("Home"), Some("Home"));
        assert_eq!(name("the Shorts link"), Some("Shorts"));
        assert_eq!(name("Learn Rust video"), Some("Learn Rust in 100 minutes 1 hour, 40 minutes"));
        assert_eq!(
            name("Bangla song 2026 full album"),
            Some("Bangla song 2026 full album 45 minutes")
        );
        assert_eq!(name("bluetooth and devices"), None, "a wrong word in three is not a match");
        assert_eq!(name("Bluetooth & devices"), Some("Bluetooth & devices"));
        assert_eq!(name("notification button"), Some("Notifications"));
        assert_eq!(name("গান শুনুন বাটন"), Some("গান শুনুন"));
        assert_eq!(name("YouTube"), None, "never the whole page");
        assert_eq!(name("Downloads"), None);
    }

    #[test]
    fn a_click_on_another_thing_is_noticed() {
        assert!(looks_different("Dhaka street food tour video", "Cricket highlights today"));
        assert!(!looks_different("Dhaka street food tour video", "Dhaka street food tour 12 min"));
        assert!(!looks_different("heart icon", "Like"));
        assert!(!looks_different("the settings button", "More options"));
        assert!(!looks_different("ঢাকার খাবার ভিডিও", "Dhaka street food"));
    }

    #[test]
    fn two_of_the_same_name_need_the_place() {
        let page = [
            at("More", ElementKind::Button, 100, 100),
            at("More", ElementKind::Button, 100, 700),
            // The label inside the second one.
            Element { name: "More".into(), rect: (130, 705, 40, 20), kind: ElementKind::Other },
        ];
        assert_eq!(best_match("More", None, &page), None);
        let second = best_match("More", Some((150, 715)), &page).unwrap();
        assert_eq!(second.rect.1, 700);
        // The AI's point is a little off: the name puts it right.
        let first = best_match("More button", Some((240, 150)), &page).unwrap();
        assert_eq!(first.rect.1, 100);
    }

    #[test]
    fn only_clicks_that_matter_are_asked_about() {
        for (name, button) in [
            ("Delete", true), ("Send", true), ("the blue Send button", false),
            ("Buy now", false), ("Sign out", false), ("মুছে ফেলুন", true),
            ("Pay ৳500", true),
        ] {
            assert!(risky_name(name, button), "{name}");
        }
        for (name, button) in [
            ("Information", true), ("Display", false), ("Sender list", false),
            ("How to send money home from abroad in 2026", false), ("Play", true),
            ("Notifications", true), ("How to send money safely", false),
        ] {
            assert!(!risky_name(name, button), "{name}");
        }
    }
}
