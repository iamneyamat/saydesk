//! What went wrong, written down. SayDesk has no console window, so
//! without this a crash leaves nothing to look at.
//!
//! The note stays on this PC. It holds the version, the place in the
//! program and the steps that led there; never what was said or typed.

use std::io::Write;
use std::path::PathBuf;

const MOST: u64 = 200 * 1024;

pub fn file() -> PathBuf {
    crate::prefs::folder().join("crash.txt")
}

pub fn install() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let place = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown place".into());
        let what = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_default();
        let thread = std::thread::current();
        let note = entry(
            &chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            thread.name().unwrap_or("unnamed"),
            &place,
            &what,
            &std::backtrace::Backtrace::force_capture().to_string(),
        );
        let _ = append(&file(), &note);
        before(info);
    }));
}

fn entry(at: &str, thread: &str, place: &str, what: &str, steps: &str) -> String {
    // A message can carry a piece of text from the program: keep it short.
    let what: String = what.chars().take(300).collect();
    format!(
        "---- {at}  SayDesk {}\nthread: {thread}\nplace: {place}\nreason: {what}\n{steps}\n",
        env!("CARGO_PKG_VERSION")
    )
}

fn append(path: &std::path::Path, note: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Start over instead of growing for ever.
    let fresh = std::fs::metadata(path).is_ok_and(|m| m.len() > MOST);
    let mut out = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(!fresh)
        .truncate(fresh)
        .open(path)?;
    out.write_all(note.as_bytes())
}

/// Something was written since the last look: say so once.
pub fn unseen() -> Option<String> {
    let changed = std::fs::metadata(file()).ok()?.modified().ok()?;
    let at = changed.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs().to_string();
    if crate::prefs::load("crash_seen").as_deref() == Some(&at) {
        return None;
    }
    crate::prefs::save("crash_seen", &at);
    Some(format!(
        "Something went wrong in SayDesk last time. The details are in {}",
        file().display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_names_the_place_and_stays_short() {
        let note = entry("2026-12-29 10:00:00", "main", "src/a.rs:1:2", &"x".repeat(900), "0: main");
        assert!(note.contains("place: src/a.rs:1:2") && note.contains("0: main"));
        assert!(note.len() < 600);
    }

    #[test]
    fn the_file_does_not_grow_for_ever() {
        let path = std::env::temp_dir().join(format!("saydesk-crash-{}.txt", std::process::id()));
        std::fs::write(&path, vec![b'a'; MOST as usize + 1]).unwrap();
        append(&path, "new").unwrap();
        append(&path, "er").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "newer");
        let _ = std::fs::remove_file(path);
    }
}
