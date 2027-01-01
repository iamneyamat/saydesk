//! Every message a person can read has its Bangla. This reads the
//! source, so a new message without one fails here and not on the
//! screen of somebody who reads Bangla. A text that no person reads
//! (for the AI, a path, a script) goes into `words_not_shown.txt`.

use std::collections::BTreeSet;
use std::path::Path;

use agent_core::words::say;

/// Files whose texts no person reads in the app: the command line, what
/// only the AI gets, the words people say, and the lists themselves.
/// Every other file of the two crates is read, a new one too.
const NOT_READ: &[&str] = &[
    "agent-core/src/words.rs",
    "agent-core/src/catalog.rs",
    "agent-core/src/parser.rs",
    "agent-core/src/marks.rs",
    "agent-app/src/cli.rs",
    "agent-app/src/providers/real_tasks.rs",
    "agent-app/src/providers/hidden_tasks.rs",
    "agent-app/src/live/tools.rs",
];

fn rust_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// The text literals of a Rust file, without comments and tests.
fn literals(source: &str) -> Vec<String> {
    let source = source.replace("\r\n", "\n");
    let source = source.split("#[cfg(test)]\nmod ").next().unwrap_or_default();
    let c: Vec<char> = source.chars().collect();
    let (mut i, mut out) = (0, Vec::new());
    while i < c.len() {
        match c[i] {
            '/' if c.get(i + 1) == Some(&'/') => while i < c.len() && c[i] != '\n' { i += 1 },
            'r' if c.get(i + 1) == Some(&'#') && c.get(i + 2) == Some(&'"') => {
                i += 3;
                while i + 1 < c.len() && !(c[i] == '"' && c[i + 1] == '#') { i += 1 }
                i += 2;
            }
            // '"' and '\'' are letters, not the start of a text.
            '\'' if c.get(i + 1) == Some(&'\\') => i += 4,
            '\'' if c.get(i + 2) == Some(&'\'') => i += 3,
            '"' => {
                i += 1;
                let mut text = String::new();
                while i < c.len() && c[i] != '"' {
                    if c[i] == '\\' {
                        i += 1;
                        match c[i] {
                            '\n' => while c[i + 1].is_whitespace() { i += 1 },
                            'n' => text.push('\n'),
                            other => text.push(other),
                        }
                    } else {
                        text.push(c[i]);
                    }
                    i += 1;
                }
                i += 1;
                out.push(text);
            }
            _ => i += 1,
        }
    }
    out
}

/// "Volume set to {level}%." becomes "Volume set to {}%."
fn plain(text: &str) -> String {
    let (mut out, mut inside) = (String::new(), false);
    for ch in text.replace("{{", "\u{1}").replace("}}", "\u{2}").chars() {
        match ch {
            '{' => { inside = true; out.push('{') }
            '}' => { inside = false; out.push('}') }
            _ if inside => {}
            '\u{1}' => out.push('{'),
            '\u{2}' => out.push('}'),
            _ => out.push(ch),
        }
    }
    out
}

fn reads_like_a_message(text: &str) -> bool {
    let first = text.chars().next();
    first.is_some_and(|c| c.is_ascii_uppercase() || c == '{')
        && text.contains([' ', '.'])
        && text.split(|c: char| !c.is_ascii_alphabetic()).any(|w| w.len() > 2 && w.chars().skip(1).all(|c| c.is_ascii_lowercase()))
}

#[test]
fn every_message_for_people_has_its_bangla() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let not_shown: BTreeSet<String> = std::fs::read_to_string(here.join("tests/words_not_shown.txt"))
        .unwrap_or_default().lines().map(|l| l.trim_end().replace('⏎', "\n")).collect();
    let mut missing = BTreeSet::new();
    let crates = here.join("..");
    let mut files = Vec::new();
    for name in ["agent-core/src", "agent-app/src"] {
        rust_files(&crates.join(name), &mut files);
    }
    assert!(files.len() > 40, "only {} files were found", files.len());
    for path in files {
        let file = path.strip_prefix(&crates).unwrap().to_string_lossy().replace('\\', "/");
        if NOT_READ.contains(&file.as_str()) {
            continue;
        }
        let source = std::fs::read_to_string(&path).expect(&file);
        // The stand-in for a PC without the core shows only samples.
        let source = source.split("\n// Mock adapter:").next().unwrap_or_default();
        let texts = literals(source);
        for text in texts.iter().map(|t| plain(t)).filter(|t| reads_like_a_message(t)) {
            // Only the start of a long text for the AI is listed.
            let start: String = text.chars().take(70).collect::<String>().trim_end().to_string();
            if not_shown.contains(&start) || not_shown.contains(&text) {
                continue;
            }
            let example = text.replace("{}", "7");
            if text.len() > 1_500 || say(&example, true) == example {
                missing.insert(format!("{}\t{}", file.rsplit('/').next().unwrap(), start.replace('\n', "⏎")));
            }
        }
    }
    let list: Vec<String> = missing.into_iter().collect();
    assert!(list.is_empty(), "{} messages without Bangla:\n{}", list.len(), list.join("\n"));
}
