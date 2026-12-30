//! The language of the windows: what the user picked, or that of
//! Windows. The texts of the .slint files are in `ui/lang`, the
//! messages from Rust in `agent-core/src/words_bn.txt`.

use slint::SharedString;

use crate::prefs;
use crate::Words;

/// "bn" or "en".
pub fn current() -> &'static str {
    match prefs::load("language").as_deref() {
        Some("bn") => "bn",
        Some("en") => "en",
        _ => of_windows(),
    }
}

/// What the user picked: "" is "the same as Windows".
pub fn picked() -> String {
    prefs::load("language").filter(|l| matches!(l.as_str(), "bn" | "en")).unwrap_or_default()
}

#[cfg(windows)]
fn of_windows() -> &'static str {
    const BENGALI: u16 = 0x45;
    let id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
    if id & 0x3ff == BENGALI { "bn" } else { "en" }
}

#[cfg(not(windows))]
fn of_windows() -> &'static str {
    "en"
}

/// A message from Rust in the language of the windows, for the places
/// that are not drawn by Slint.
pub fn say(message: &str) -> String {
    in_language(message, current())
}

fn in_language(message: &str, language: &str) -> String {
    #[cfg(feature = "core")]
    return agent_core::words::say(message, language == "bn");
    #[cfg(not(feature = "core"))]
    return if language.is_empty() { String::new() } else { message.to_string() };
}

/// Give a window its language. Again after the user picked another one.
pub fn teach(words: &Words) {
    words.on_translate(|text: SharedString, language: SharedString| {
        in_language(&text, &language).into()
    });
    let language = current();
    words.set_lang(language.into());
    if let Err(e) = slint::select_bundled_translation(language) {
        eprintln!("language {language}: {e}");
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    fn slint_files(dir: &Path, out: &mut String) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                slint_files(&path, out);
            } else if path.extension().is_some_and(|e| e == "slint") {
                out.push_str(&std::fs::read_to_string(path).unwrap());
            }
        }
    }

    /// The text that starts right after a quote, up to the closing one.
    fn quoted(rest: &str) -> String {
        let mut out = String::new();
        let mut chars = rest.chars();
        while let Some(ch) = chars.next() {
            match ch {
                '"' => break,
                '\\' => match chars.next() {
                    Some('n') => out.push('\n'),
                    Some(other) => out.push(other),
                    None => break,
                },
                _ => out.push(ch),
            }
        }
        out
    }

    /// Every fixed text of the windows has its Bangla, and the list
    /// holds nothing that is no longer on a page.
    #[test]
    fn every_fixed_text_has_its_bangla() {
        let ui = Path::new(env!("CARGO_MANIFEST_DIR")).join("ui");
        let mut pages = String::new();
        slint_files(&ui, &mut pages);
        let used: BTreeSet<String> = pages
            .split("@tr(")
            .skip(1)
            .filter_map(|rest| rest.trim_start().strip_prefix('"').map(quoted))
            .collect();
        assert!(used.len() > 200, "only {} texts were found", used.len());

        let list = std::fs::read_to_string(ui.join("lang/bn/LC_MESSAGES/agent-app.po")).unwrap();
        let (mut known, mut wrong) = (BTreeSet::new(), Vec::new());
        let mut id = String::new();
        for line in list.lines() {
            if let Some(rest) = line.strip_prefix("msgid \"") {
                id = quoted(rest);
            } else if let Some(rest) = line.strip_prefix("msgstr \"") {
                if id.is_empty() {
                    continue;
                }
                let bangla = quoted(rest);
                if bangla.is_empty() || bangla.matches('{').count() != id.matches('{').count() {
                    wrong.push(id.clone());
                }
                assert!(known.insert(id.clone()), "twice in the list: {id}");
            }
        }
        let missing: Vec<_> = used.difference(&known).collect();
        let unused: Vec<_> = known.difference(&used).collect();
        assert!(missing.is_empty(), "without Bangla: {missing:#?}");
        assert!(unused.is_empty(), "no longer on a page: {unused:#?}");
        assert!(wrong.is_empty(), "empty, or a different number of {{}}: {wrong:#?}");
    }
}
