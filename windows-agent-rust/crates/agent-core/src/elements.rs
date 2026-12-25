//! Which thing on the screen did the user mean? Pure matching between
//! the words the user said and the names Windows gives, so the rules
//! can be tested without a screen.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ElementKind {
    Button,
    Link,
    Tab,
    Check,
    Item,
    Field,
    Slider,
    /// Pick one from a list; nothing can be typed freely.
    Choice,
    /// Windows, panes, whole pages: never the thing to click.
    Frame,
    #[default]
    Other,
}

/// One thing on the screen the AI may name by its number, instead of
/// guessing a place in a picture.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ScreenItem {
    /// What Windows calls it; a box without a name gets the words
    /// written next to it.
    pub name: String,
    /// The name is only what stands beside it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub near: bool,
    pub kind: ElementKind,
    pub rect: (i64, i64, i64, i64),
    /// The program's own name for it. Never shown, often stable.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub auto_id: String,
    /// What a box holds now. Never read from a password box.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    pub focused: bool,
    pub off: bool,
    pub password: bool,
    /// Ticked, chosen or open, for things that can be.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on: Option<bool>,
    /// The window it is in. 0 = a saved step: any window will do.
    pub window: i64,
}

impl ScreenItem {
    pub fn center(&self) -> (i64, i64) {
        let (x, y, w, h) = self.rect;
        (x + w / 2, y + h / 2)
    }
    pub fn label(&self) -> String {
        let name: String = self.name.trim().chars().take(80).collect();
        if !name.is_empty() {
            return if self.near { format!("box near {name}") } else { name };
        }
        match self.kind {
            ElementKind::Field if self.password => "the password box",
            ElementKind::Field => "the text box",
            ElementKind::Button => "the button without a name",
            _ => "it",
        }
        .to_string()
    }
    /// As a saved step: what it is, not what it held.
    pub fn for_recipe(&self) -> Self {
        Self { value: None, focused: false, window: 0, ..self.clone() }
    }
}

/// Is this the box that writes over several lines? Then new text goes
/// after the old one instead of replacing it.
pub fn holds_many_lines(item: &ScreenItem) -> bool {
    item.rect.3 >= 60 || item.value.as_deref().is_some_and(|v| v.trim().contains('\n'))
}

/// Words beside a box without a name are its name: on its left in the
/// same row, or right above it.
pub fn words_beside(
    rect: (i64, i64, i64, i64),
    words: &[(String, (i64, i64, i64, i64))],
) -> Option<String> {
    let (x, y, w, h) = rect;
    words
        .iter()
        .filter(|(text, _)| (1..=60).contains(&text.trim().chars().count()))
        .filter_map(|(text, (tx, ty, tw, th))| {
            let row = (ty + th / 2 - y).abs().min((ty + th / 2 - (y + h / 2)).abs());
            let left = x - (tx + tw);
            let above = y - (ty + th);
            let away = if (-4..=220).contains(&left) && row <= h.min(40) / 2 + 8 {
                left.max(0)
            } else if (-4..=48).contains(&above) && *tx < x + w && tx + tw > x - 8 {
                above.max(0) * 2 + (tx - x).abs() / 8
            } else {
                return None;
            };
            Some((away, text.trim().to_string()))
        })
        .min_by_key(|(away, _)| *away)
        .map(|(_, text)| text)
}

/// Most of what an AI needs, without a wall of links: boxes always,
/// then buttons and the rest in the order of the screen.
pub fn keep_useful(items: Vec<ScreenItem>, limit: usize) -> Vec<ScreenItem> {
    let mut kept: Vec<ScreenItem> = Vec::new();
    for item in items {
        if matches!(item.kind, ElementKind::Frame | ElementKind::Other)
            || item.rect.2 < 4
            || item.rect.3 < 4
            || (item.name.trim().is_empty()
                && !matches!(item.kind, ElementKind::Field | ElementKind::Choice | ElementKind::Button))
        {
            continue;
        }
        // A link inside its own list row is one thing, not two.
        let (cx, cy) = item.center();
        let twin = kept.iter_mut().rev().take(6).find(|k| {
            k.name == item.name && k.kind != ElementKind::Field && item.kind != ElementKind::Field && {
                let (x, y, w, h) = k.rect;
                (x..=x + w).contains(&cx) && (y..=y + h).contains(&cy)
            }
        });
        match twin {
            Some(twin) if twin.kind == ElementKind::Item && item.kind != ElementKind::Item => *twin = item,
            Some(_) => {}
            None => kept.push(item),
        }
    }
    if kept.len() > limit {
        let weight = |i: &ScreenItem| match i.kind {
            _ if i.focused => 0,
            ElementKind::Field | ElementKind::Choice => 0,
            ElementKind::Button | ElementKind::Check | ElementKind::Slider => 1,
            ElementKind::Tab => 2,
            _ => 3,
        };
        let mut order: Vec<usize> = (0..kept.len()).collect();
        order.sort_by_key(|&i| (weight(&kept[i]), i));
        order.truncate(limit);
        order.sort_unstable();
        kept = order.into_iter().map(|i| kept[i].clone()).collect();
    }
    kept
}

/// The list as the AI reads it. The number is the place in the list,
/// from 1; x,y is the middle on the 0-1000 grid of the picture.
pub fn describe(items: &[ScreenItem], screen: (i64, i64, i64, i64)) -> String {
    let short = |text: &str, most: usize| {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ").replace('"', "'");
        if text.chars().count() > most {
            format!("{}…", text.chars().take(most).collect::<String>())
        } else {
            text
        }
    };
    let mut out = String::new();
    for (index, item) in items.iter().enumerate() {
        let kind = match item.kind {
            ElementKind::Button => "button",
            ElementKind::Link => "link",
            ElementKind::Tab => "tab",
            ElementKind::Check => "tick",
            ElementKind::Item => "item",
            ElementKind::Field => "box",
            ElementKind::Choice => "choice",
            ElementKind::Slider => "slider",
            _ => "thing",
        };
        let (cx, cy) = item.center();
        out.push_str(&format!(
            "{} {kind} {}{},{}",
            index + 1,
            match short(&item.name, 70) {
                name if name.is_empty() => "without a name ".to_string(),
                name if item.near => format!("(beside \"{name}\") "),
                name => format!("\"{name}\" "),
            },
            (cx - screen.0) * 1000 / screen.2.max(1),
            (cy - screen.1) * 1000 / screen.3.max(1),
        ));
        if item.rect.3 >= 60 && item.kind == ElementKind::Field {
            out.push_str(" large");
        }
        if item.password {
            out.push_str(" password");
        } else if let Some(value) = &item.value {
            out.push_str(&format!(" holds \"{}\"", short(value, 120)));
        }
        if item.focused {
            out.push_str(" cursor-here");
        }
        match item.on {
            Some(true) => out.push_str(" on"),
            Some(false) if item.kind == ElementKind::Check => out.push_str(" not-ticked"),
            _ => {}
        }
        if item.off {
            out.push_str(" disabled");
        }
        out.push('\n');
    }
    out
}

/// The same thing again, a moment later: pages move and lists are made
/// anew, but the click must land on what was chosen and on nothing
/// else. None when it is gone or cannot be told from another.
pub fn same_item(was: &ScreenItem, now: &[ScreenItem]) -> Option<usize> {
    let place = |i: &ScreenItem| was.window == 0 || i.window == was.window;
    let alike = |strict: bool| -> Vec<usize> {
        (0..now.len())
            .filter(|&i| {
                let it = &now[i];
                place(it)
                    && it.kind == was.kind
                    && it.password == was.password
                    && if strict {
                        it.name == was.name && it.auto_id == was.auto_id
                    } else if was.auto_id.is_empty() || it.auto_id.is_empty() {
                        it.name == was.name && !was.name.trim().is_empty()
                    } else {
                        // One of the two may change by itself: a page
                        // makes new ids, a box shows a new hint.
                        (it.name == was.name && !was.name.trim().is_empty())
                            || (it.auto_id == was.auto_id && was.kind == ElementKind::Field)
                    }
            })
            .collect()
    };
    let mut candidates = alike(true);
    if candidates.is_empty() {
        candidates = alike(false);
    }
    if candidates.len() <= 1 {
        return candidates.pop();
    }
    let (cx, cy) = was.center();
    let away = |i: usize| {
        let (x, y) = now[i].center();
        (x - cx).abs() + (y - cy).abs()
    };
    candidates.sort_by_key(|&i| away(i));
    (away(candidates[0]) <= 24 && away(candidates[1]) > away(candidates[0]) + 8)
        .then_some(candidates[0])
}

/// The box the words mean, for "write it in the note box".
pub fn best_box(into: &str, near: Option<(i64, i64)>, items: &[ScreenItem]) -> Option<usize> {
    let boxes: Vec<usize> = (0..items.len())
        .filter(|&i| {
            matches!(items[i].kind, ElementKind::Field | ElementKind::Choice) && !items[i].off
        })
        .collect();
    let named: Vec<Element> = boxes
        .iter()
        .map(|&i| Element {
            name: items[i].name.clone(),
            rect: items[i].rect,
            // A button of the same name is not in the race here.
            kind: ElementKind::Field,
        })
        .collect();
    if let Some(found) = best_match(into, near, &named).or_else(|| best_match(into, None, &named)) {
        let at = named.iter().position(|e| std::ptr::eq(e, found))?;
        return Some(boxes[at]);
    }
    // Not the name, but the AI pointed right into one of them.
    let (x, y) = near?;
    boxes.into_iter().find(|&i| {
        let (left, top, w, h) = items[i].rect;
        (left..=left + w).contains(&x) && (top..=top + h).contains(&y)
    })
}

/// Did the text arrive? Programs change blanks and line ends, and a
/// long text may be cut in what they tell.
pub fn text_arrived(wanted: &str, shown: &str) -> bool {
    let bare = |t: &str| -> String {
        t.chars()
            .filter(|c| !c.is_whitespace() && !"\u{200b}\u{200c}\u{200d}\u{feff}\u{fffc}".contains(*c))
            .collect()
    };
    let (wanted, shown) = (bare(wanted), bare(shown));
    if wanted.is_empty() || shown.contains(&wanted) {
        return true;
    }
    // Smart quotes and an autocorrected word are still the same text.
    let (a, b): (Vec<char>, Vec<char>) = (wanted.chars().collect(), shown.chars().collect());
    if a.len() < 12 || b.len() < a.len() * 9 / 10 {
        return false;
    }
    let tail = &b[b.len().saturating_sub(a.len())..];
    let same = a.iter().zip(tail).filter(|(x, y)| x == y).count();
    same * 10 >= a.len() * 8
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

/// A command window: text there is a command, not a note.
pub fn is_console(program: &str) -> bool {
    ["windowsterminal", "cmd", "powershell", "pwsh", "conhost", "openconsole"]
        .contains(&program.to_lowercase().trim_end_matches(".exe"))
}

/// The AI pointed at one thing in the picture, but there stands a
/// button that sends, deletes or pays, and nothing in its words said
/// so. That is a miss, not a click. An unknown name alone proves
/// nothing: an "X icon" is called "Close".
pub fn hits_danger(target: &str, there: &str) -> bool {
    if !risky_name(there, true) {
        return false;
    }
    let (said, name) = (words(target), words(there));
    !said.iter().any(|s| name.iter().any(|n| same_word(s, n)))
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
    "checkout", "confirm", "submit", "overwrite", "replace", "logout", "discard",
    "reset", "transfer", "donate", "subscribe", "unsubscribe",
];
const RISKY_PARTS: &[&str] = &[
    "sign out", "log out", "clear all", "place order", "shut down", "restart now",
    "empty trash", "empty bin", "empty recycle", "empty the ", "empty folder", "empty spam", "empty junk",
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

    fn item(name: &str, kind: ElementKind, y: i64) -> ScreenItem {
        ScreenItem { name: name.into(), kind, rect: (100, y, 200, 30), window: 7, ..Default::default() }
    }

    #[test]
    fn the_chosen_thing_is_found_again_or_not_at_all() {
        let note = item("Note", ElementKind::Field, 100);
        let submit = item("Submit", ElementKind::Button, 200);
        let moved = vec![item("Submit", ElementKind::Button, 260), item("Note", ElementKind::Field, 160)];
        assert_eq!(same_item(&note, &moved), Some(1), "the page moved down");
        assert_eq!(same_item(&submit, &moved), Some(0));
        assert_eq!(same_item(&note, &moved[..1]), None, "gone: never the button instead");
        let mut elsewhere = moved.clone();
        elsewhere.iter_mut().for_each(|i| i.window = 8);
        assert_eq!(same_item(&note, &elsewhere), None, "another window has one too");
        assert_eq!(same_item(&note.for_recipe(), &elsewhere), Some(1));
        // Ten rows with the same button: only the one that stayed put.
        let rows: Vec<_> = (0..10).map(|i| item("Delete", ElementKind::Button, i * 40)).collect();
        assert_eq!(same_item(&rows[4], &rows), Some(4));
        let scrolled: Vec<_> = (0..10).map(|i| item("Delete", ElementKind::Button, i * 40 + 20)).collect();
        assert_eq!(same_item(&rows[4], &scrolled), None, "cannot tell which one it was");
    }

    #[test]
    fn a_box_without_a_name_gets_the_words_beside_it() {
        let words = vec![
            ("Your note".to_string(), (100, 80, 90, 18)),
            ("Email".to_string(), (20, 205, 60, 18)),
            ("Something far away".to_string(), (900, 900, 100, 18)),
        ];
        assert_eq!(words_beside((100, 102, 400, 120), &words).as_deref(), Some("Your note"));
        assert_eq!(words_beside((100, 200, 300, 28), &words[1..]).as_deref(), Some("Email"));
        assert_eq!(words_beside((100, 500, 300, 28), &words), None);
    }

    #[test]
    fn the_list_is_short_and_numbered() {
        let mut items = vec![
            item("Video", ElementKind::Item, 0),
            item("Video", ElementKind::Link, 2),
            item("", ElementKind::Link, 50),
            ScreenItem { value: Some("old \"text\"".into()), focused: true, ..item("", ElementKind::Field, 100) },
        ];
        items.extend((0..300).map(|i| item(&format!("Link {i}"), ElementKind::Link, 200 + i * 40)));
        let kept = keep_useful(items, 50);
        assert_eq!(kept.len(), 50);
        assert_eq!((kept[0].kind, kept[0].name.as_str()), (ElementKind::Link, "Video"));
        assert_eq!(kept[1].kind, ElementKind::Field, "a box is always there");
        let text = describe(&kept, (0, 0, 1000, 1000));
        assert!(text.starts_with("1 link \"Video\" 200,17\n2 box without a name 200,115 holds \"old 'text'\" cursor-here\n"), "{text}");
    }

    #[test]
    fn the_right_box_is_chosen_by_name_or_place() {
        let items = vec![
            item("Submit note", ElementKind::Button, 0),
            item("Title", ElementKind::Field, 50),
            item("", ElementKind::Field, 100),
            item("Note", ElementKind::Field, 300),
        ];
        assert_eq!(best_box("note box", None, &items), Some(3));
        assert_eq!(best_box("the big area", Some((150, 110)), &items), Some(2));
        assert_eq!(best_box("the big area", None, &items), None);
    }

    #[test]
    fn arrived_text_is_recognised() {
        assert!(text_arrived("hello world", "x\r\nhello  world"));
        assert!(text_arrived("দুধ, ডিম", "বাজার: দুধ, ডিম"));
        assert!(text_arrived("It's \"done\" for today, ok", "It’s “done” for today, ok"));
        assert!(!text_arrived("hello", ""));
        assert!(!text_arrived("buy milk and eggs tomorrow", "search"));
    }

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
