//! Small choices about the look of SayDesk on this PC (theme, floating
//! style, window places): one `key=value` line each in
//! `%APPDATA%\SayDesk\prefs.txt`.

use std::path::PathBuf;
use std::sync::Mutex;

/// `%APPDATA%\SayDesk`, where the look and the crash notes are kept.
pub fn folder() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("SayDesk")
}

fn path() -> PathBuf {
    folder().join("prefs.txt")
}

/// The file as it was read once; everything that changes it goes
/// through `save`.
static PREFS: Mutex<Option<String>> = Mutex::new(None);

pub fn load(key: &str) -> Option<String> {
    let mut prefs = PREFS.lock().unwrap();
    let text =
        prefs.get_or_insert_with(|| std::fs::read_to_string(path()).unwrap_or_default());
    text.lines().find_map(|line| {
        line.split_once('=')
            .filter(|(k, _)| *k == key)
            .map(|(_, v)| v.trim().to_string())
    })
}

pub fn save(key: &str, value: &str) {
    let mut prefs = PREFS.lock().unwrap();
    let path = path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let before = std::fs::read_to_string(&path).unwrap_or_default();
    let text = with_line(&before, key, value);
    let _ = std::fs::write(path, &text);
    *prefs = Some(text);
}

fn with_line(before: &str, key: &str, value: &str) -> String {
    let start = format!("{key}=");
    let mut lines: Vec<&str> = before.lines().filter(|l| !l.starts_with(&start)).collect();
    // A line break in a value would become a line of its own.
    let line = format!("{key}={}", value.replace(['\r', '\n'], " "));
    lines.push(&line);
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::with_line;

    #[test]
    fn a_value_replaces_the_old_one_and_stays_on_its_line() {
        assert_eq!(with_line("theme=Dark\nx=1", "theme", "Light"), "x=1\ntheme=Light");
        assert_eq!(with_line("", "a", "b\nc=d"), "a=b c=d");
    }
}
