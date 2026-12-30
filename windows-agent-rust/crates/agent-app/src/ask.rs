//! Ask the person at the PC before another AI app does something that
//! matters (see mcp.rs).
//!
//! The question is a small window of its own program run
//! (`saydesk ask-user`), so it works whether or not the SayDesk app is
//! open, and the MCP server itself never needs a window. The question
//! goes in on stdin; the answer is the exit code. Everything that is not
//! a clear yes is a no: closing, Enter, Esc, a crash, no answer in time.

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Global};

use crate::{instance, look, notch, prefs, AskWindow, Theme};

const YES: i32 = 10;
const NO: i32 = 0;
/// Something went wrong, so nobody was asked.
const NOT_ASKED: i32 = 3;
const SECONDS: i32 = 60;

#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub struct Question {
    /// The app that wants it, as it names itself.
    pub who: String,
    pub question: String,
    /// The button that allows it, named after the action.
    pub yes: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
    /// No window could be shown.
    NotAsked,
}

fn answer_of(code: Option<i32>) -> Answer {
    match code {
        Some(YES) => Answer::Yes,
        Some(NO) => Answer::No,
        _ => Answer::NotAsked,
    }
}

/// Text from another program: one line, no control characters, not
/// longer than the window can show.
pub fn plain(text: &str, most: usize) -> String {
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        // These turn the reading direction around or hide text.
        .filter(|c| !matches!(*c as u32, 0x200b..=0x200f | 0x202a..=0x202e | 0x2060..=0x2069 | 0xfeff))
        .collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.chars().count() <= most {
        return clean;
    }
    let mut short: String = clean.chars().take(most.saturating_sub(1)).collect();
    short.push('…');
    short
}

/// Show the window and wait for the answer.
pub fn person(question: &Question) -> Answer {
    let Ok(exe) = std::env::current_exe() else { return Answer::NotAsked };
    let mut child = match Command::new(exe)
        .arg("ask-user")
        .stdin(Stdio::piped())
        // The parent's stdout carries MCP messages.
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(_) => return Answer::NotAsked,
    };
    if let Some(mut pipe) = child.stdin.take() {
        let _ = pipe.write_all(serde_json::to_string(question).unwrap_or_default().as_bytes());
    }
    // The window closes itself; this is for one that hangs.
    let until = Instant::now() + Duration::from_secs(SECONDS as u64 + 15);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return answer_of(status.code()),
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(60)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Answer::NotAsked;
            }
        }
    }
}

/// `saydesk ask-user`: the window itself. Returns the exit code.
pub fn run_window() -> i32 {
    let mut text = String::new();
    if std::io::stdin().take(16 * 1024).read_to_string(&mut text).is_err() {
        return NOT_ASKED;
    }
    let Ok(question) = serde_json::from_str::<Question>(&text) else { return NOT_ASKED };
    // One question at a time. While it is open the other AI apps'
    // actions wait, so none of them can press the button.
    let Some(_claim) = instance::claim(instance::QUESTION) else { return NOT_ASKED };
    let Ok(window) = AskWindow::new() else { return NOT_ASKED };
    look::apply(&Theme::get(&window), &prefs::load("theme").unwrap_or_default());
    crate::language::teach(&crate::Words::get(&window));
    window.set_who(question.who.into());
    window.set_question(question.question.into());
    window.set_yes_text(question.yes.into());
    window.set_seconds_left(SECONDS);

    let code = std::rc::Rc::new(std::cell::Cell::new(NO));
    let said = code.clone();
    window.on_answer(move |yes| {
        said.set(if yes { YES } else { NO });
        let _ = slint::quit_event_loop();
    });
    window.window().on_close_requested(|| {
        let _ = slint::quit_event_loop();
        slint::CloseRequestResponse::HideWindow
    });
    let weak = window.as_weak();
    slint::Timer::single_shot(Duration::from_millis(30), move || {
        if let Some(window) = weak.upgrade() {
            place(&window);
        }
    });
    let weak = window.as_weak();
    slint::Timer::single_shot(Duration::from_millis(700), move || {
        if let Some(window) = weak.upgrade() {
            window.set_ready(true);
        }
    });
    let weak = window.as_weak();
    let clock = slint::Timer::default();
    clock.start(slint::TimerMode::Repeated, Duration::from_secs(1), move || {
        let Some(window) = weak.upgrade() else { return };
        let left = window.get_seconds_left() - 1;
        window.set_seconds_left(left);
        if left <= 0 {
            let _ = slint::quit_event_loop();
        }
    });
    if window.run().is_err() {
        return NOT_ASKED;
    }
    code.get()
}

/// Under the notch, in the middle of the main screen, and not in
/// pictures: an AI that looks at the screen has no button to press.
fn place(window: &AskWindow) {
    let (left, top, width, _) = crate::pointer::work_area();
    let scale = window.window().scale_factor();
    let own = window.window().size().width as i32;
    window.window().set_position(slint::PhysicalPosition::new(
        left + (width - own) / 2,
        top + (96.0 * scale) as i32,
    ));
    #[cfg(windows)]
    if let Some(handle) = notch::handle_of(window.window()) {
        use windows::Win32::UI::WindowsAndMessaging::{
            SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE,
        };
        // SAFETY: a live window of this thread.
        unsafe {
            let _ = SetWindowDisplayAffinity(handle, WDA_EXCLUDEFROMCAPTURE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_yes_code_is_a_yes() {
        assert_eq!(answer_of(Some(YES)), Answer::Yes);
        assert_eq!(answer_of(Some(NO)), Answer::No);
        // A crash, an unknown option, a killed window.
        for code in [None, Some(1), Some(2), Some(NOT_ASKED), Some(101), Some(-1)] {
            assert_eq!(answer_of(code), Answer::NotAsked);
        }
    }

    #[test]
    fn text_from_another_app_cannot_dress_up_the_window() {
        assert_eq!(plain("a\r\n\n\tb", 80), "a b");
        assert_eq!(plain("safe\u{202e}exe.txt\u{200b}", 80), "safeexe.txt");
        assert_eq!(plain("অভ্র কীবোর্ড", 80), "অভ্র কীবোর্ড");
        assert_eq!(plain("abcdef", 4), "abc…");
    }
}
