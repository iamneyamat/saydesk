//! Ctrl+Windows and Windows+Space as the talk key.
//!
//! Windows gives neither of them out, so a keyboard hook watches for
//! them, and only while one of them is chosen. It keeps and passes on
//! nothing of what is typed: it knows the two keys it waits for and
//! that some other key was pressed in between.
//!
//! Ctrl+Windows is also the beginning of other shortcuts (with D, with
//! the arrow keys), so it counts when it is let go with nothing else
//! pressed, or when it is held for a moment.

use super::hotkey::{Chord, TalkKey, HOLD_AFTER};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// Ctrl+Windows held so long is no other shortcut any more.
const SURELY_HELD: Duration = Duration::from_millis(350);

const SPACE: u32 = 0x20;
const LEFT_WIN: u32 = 0x5b;
const RIGHT_WIN: u32 = 0x5c;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Turn {
    /// The chord is down.
    Down,
    /// Another key came: it was the start of something else.
    Broken,
    LetGo,
}

/// What to do with one key event.
#[derive(Debug, Default, PartialEq)]
struct Act {
    turn: Option<Turn>,
    /// No other program gets this key.
    swallow: bool,
    /// Press a key nobody uses, or Windows opens its Start menu when
    /// the Windows key comes up.
    hide_win: bool,
}

#[derive(Debug)]
struct Watch {
    chord: Chord,
    ctrl: bool,
    win: bool,
    space: bool,
    /// Alt, Shift or anything else is down or was pressed in between.
    other: bool,
    active: bool,
}

impl Watch {
    fn new(chord: Chord) -> Self {
        Self { chord, ctrl: false, win: false, space: false, other: false, active: false }
    }

    fn key(&mut self, vk: u32, down: bool) -> Act {
        let ctrl = matches!(vk, 0x11 | 0xa2 | 0xa3);
        let win = matches!(vk, LEFT_WIN | RIGHT_WIN);
        let mut act = Act::default();
        match self.chord {
            Chord::CtrlWin => {
                if ctrl || win {
                    let held = if ctrl { &mut self.ctrl } else { &mut self.win };
                    let fresh = *held != down;
                    *held = down;
                    if down && fresh && self.ctrl && self.win && !self.other {
                        self.active = true;
                        act = Act { turn: Some(Turn::Down), hide_win: true, ..act };
                    } else if !down && self.active {
                        self.active = false;
                        act.turn = Some(Turn::LetGo);
                    }
                    if !self.ctrl && !self.win {
                        self.other = false;
                    }
                } else if down {
                    self.other = self.ctrl || self.win;
                    if std::mem::take(&mut self.active) {
                        act.turn = Some(Turn::Broken);
                    }
                }
            }
            Chord::WinSpace => {
                if win {
                    self.win = down;
                    if !down {
                        self.other = false;
                    }
                } else if vk == SPACE {
                    if down && self.win && !self.ctrl && !self.other && !self.space {
                        self.active = true;
                        act = Act { turn: Some(Turn::Down), hide_win: true, ..act };
                    }
                    self.space = down;
                    act.swallow = self.active;
                    if !down && std::mem::take(&mut self.active) {
                        act.turn = Some(Turn::LetGo);
                    }
                } else if ctrl {
                    self.ctrl = down;
                } else {
                    // Alt and Shift with them are other shortcuts.
                    self.other = down && self.win;
                }
            }
        }
        act
    }
}

/// Turns what the hook saw into presses. On its own thread: the hook
/// must answer at once, or Windows takes it out.
fn listen(chord: Chord, turns: Receiver<Turn>, key: TalkKey) {
    while let Ok(turn) = turns.recv() {
        if turn != Turn::Down {
            continue;
        }
        let since = Instant::now();
        // Windows+Space is nobody else's any more: start at once.
        if chord == Chord::CtrlWin {
            match turns.recv_timeout(SURELY_HELD) {
                Err(RecvTimeoutError::Timeout) => {}
                Ok(Turn::LetGo) => {
                    (key.pressed)();
                    continue;
                }
                _ => continue,
            }
        }
        super::hotkey::DOWN.store(true, std::sync::atomic::Ordering::SeqCst);
        (key.pressed)();
        while let Ok(turn) = turns.recv_timeout(Duration::from_secs(120)) {
            if turn == Turn::LetGo {
                break;
            }
        }
        if since.elapsed() >= HOLD_AFTER {
            (key.released)();
        }
        super::hotkey::DOWN.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

#[cfg(windows)]
pub use hook::start;

#[cfg(windows)]
mod hook {
    use super::*;
    use std::sync::Mutex;
    use std::thread::JoinHandle;
    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VIRTUAL_KEY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, GetMessageW, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx, HC_ACTION, KBDLLHOOKSTRUCT,
        LLKHF_INJECTED, MSG, WH_KEYBOARD_LL, WM_KEYDOWN, WM_SYSKEYDOWN, WM_TIMER,
    };

    /// Assigned to no key; AutoHotkey uses it for the same purpose.
    const NOBODYS_KEY: u16 = 0xe8;

    struct State {
        watch: Watch,
        turns: Sender<Turn>,
    }
    static STATE: Mutex<Option<State>> = Mutex::new(None);

    fn press_nobodys_key() {
        let key = |flags: KEYBD_EVENT_FLAGS| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(NOBODYS_KEY), dwFlags: flags, ..Default::default() } },
        };
        unsafe { SendInput(&[key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)], std::mem::size_of::<INPUT>() as i32) };
    }

    unsafe extern "system" fn on_key(code: i32, what: WPARAM, about: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            let event = unsafe { &*(about.0 as *const KBDLLHOOKSTRUCT) };
            // Keys that a program presses, SayDesk too, are not the user's.
            let real = event.flags.0 & LLKHF_INJECTED.0 == 0 || cfg!(test) && event.vkCode != NOBODYS_KEY as u32;
            if real {
                let down = matches!(what.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
                let mut act = Act::default();
                if let Ok(mut state) = STATE.try_lock() {
                    if let Some(state) = state.as_mut() {
                        act = state.watch.key(event.vkCode, down);
                        if let Some(turn) = act.turn {
                            let _ = state.turns.send(turn);
                        }
                    }
                }
                if act.hide_win {
                    press_nobodys_key();
                }
                if act.swallow {
                    return LRESULT(1);
                }
            }
        }
        unsafe { CallNextHookEx(None, code, what, about) }
    }

    /// The thread that holds the hook; WM_QUIT ends it.
    pub fn start(chord: Chord, key: TalkKey) -> Result<(u32, JoinHandle<()>), String> {
        let (tx, rx) = std::sync::mpsc::channel();
        let running = std::thread::spawn(move || unsafe {
            let (turns, heard) = std::sync::mpsc::channel();
            let set = || SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), None, 0);
            let mut hook = match set() {
                Ok(hook) => hook,
                Err(e) => {
                    let _ = tx.send(Err(format!("Windows could not watch for this shortcut. {e}")));
                    return;
                }
            };
            *STATE.lock().unwrap_or_else(|e| e.into_inner()) = Some(State { watch: Watch::new(chord), turns: turns.clone() });
            std::thread::spawn(move || listen(chord, heard, key));
            let _ = tx.send(Ok(GetCurrentThreadId()));
            // On a very busy PC Windows drops a hook without a word.
            SetTimer(None, 0, 60_000, None);
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                if msg.message == WM_TIMER {
                    if let Ok(new) = set() {
                        let _ = UnhookWindowsHookEx(hook);
                        hook = new;
                    }
                }
            }
            let _ = UnhookWindowsHookEx(hook);
            let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
            // The next one may have begun already.
            if state.as_ref().is_some_and(|s| s.watch.chord == chord) {
                *state = None;
            }
        });
        let thread = rx.recv().unwrap_or_else(|_| Err("The shortcut could not start.".into()))?;
        Ok((thread, running))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    const CTRL: u32 = 0xa2;
    const WIN: u32 = LEFT_WIN;

    fn turns(chord: Chord, keys: &[(u32, bool)]) -> Vec<Turn> {
        let mut watch = Watch::new(chord);
        keys.iter().filter_map(|(vk, down)| watch.key(*vk, *down).turn).collect()
    }

    #[test]
    fn ctrl_and_windows_alone_count_and_longer_shortcuts_do_not() {
        use Turn::*;
        let d = b'D' as u32;
        assert_eq!(turns(Chord::CtrlWin, &[(CTRL, true), (WIN, true), (WIN, false), (CTRL, false)]), [Down, LetGo]);
        assert_eq!(turns(Chord::CtrlWin, &[(WIN, true), (CTRL, true), (CTRL, true), (CTRL, false), (WIN, false)]), [Down, LetGo]);
        // Ctrl+Windows+D, and Ctrl+Windows+arrow twice without letting go.
        assert_eq!(turns(Chord::CtrlWin, &[(CTRL, true), (WIN, true), (d, true), (d, false), (WIN, false), (CTRL, false)]), [Down, Broken]);
        assert_eq!(turns(Chord::CtrlWin, &[(CTRL, true), (d, true), (WIN, true), (WIN, false), (CTRL, false)]), []);
        // Each of them alone, and the next one works again.
        assert_eq!(turns(Chord::CtrlWin, &[(WIN, true), (WIN, false), (CTRL, true), (d, true), (d, false), (CTRL, false),
                                           (CTRL, true), (WIN, true), (CTRL, false), (WIN, false)]), [Down, LetGo]);
    }

    #[test]
    fn windows_space_is_taken_and_a_plain_space_is_not() {
        let mut watch = Watch::new(Chord::WinSpace);
        assert_eq!(watch.key(SPACE, true), Act::default());
        assert_eq!(watch.key(SPACE, false), Act::default());
        assert_eq!(watch.key(WIN, true), Act::default());
        assert_eq!(watch.key(SPACE, true), Act { turn: Some(Turn::Down), swallow: true, hide_win: true });
        assert_eq!(watch.key(SPACE, true), Act { turn: None, swallow: true, hide_win: false }, "held down");
        // The Windows key first: Space must not reach the program.
        assert_eq!(watch.key(WIN, false), Act::default());
        assert_eq!(watch.key(SPACE, false), Act { turn: Some(Turn::LetGo), swallow: true, hide_win: false });
        assert_eq!(watch.key(SPACE, true), Act::default());
        assert_eq!(turns(Chord::WinSpace, &[(WIN, true), (0xa0, true), (SPACE, true), (SPACE, false)]), [], "with Shift");
    }

    #[test]
    fn a_tap_is_one_press_and_holding_ends_with_a_release() {
        let run = |chord: Chord, steps: &[(Turn, u64)]| {
            let did = Arc::new(Mutex::new(Vec::new()));
            let (p, r) = (did.clone(), did.clone());
            let key = TalkKey {
                pressed: Arc::new(move || p.lock().unwrap().push("press")),
                released: Arc::new(move || r.lock().unwrap().push("release")),
            };
            let (tx, rx) = std::sync::mpsc::channel();
            let job = std::thread::spawn(move || listen(chord, rx, key));
            for (turn, then) in steps {
                tx.send(*turn).unwrap();
                std::thread::sleep(Duration::from_millis(*then));
            }
            drop(tx);
            job.join().unwrap();
            let did = did.lock().unwrap().clone();
            did
        };
        use Turn::*;
        assert_eq!(run(Chord::CtrlWin, &[(Down, 60), (LetGo, 10)]), ["press"]);
        assert_eq!(run(Chord::CtrlWin, &[(Down, 60), (Broken, 10), (Down, 60), (LetGo, 10)]), ["press"]);
        assert_eq!(run(Chord::CtrlWin, &[(Down, 700), (LetGo, 10)]), ["press", "release"]);
        assert_eq!(run(Chord::WinSpace, &[(Down, 60), (LetGo, 10)]), ["press"]);
        assert_eq!(run(Chord::WinSpace, &[(Down, 600), (LetGo, 10)]), ["press", "release"]);
    }

    /// With real key events from Windows, through the real hook.
    #[cfg(windows)]
    #[test]
    #[ignore = "presses Ctrl, Windows and Space on this PC"]
    fn the_hook_hears_real_keys() {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        for (text, keys) in [("Ctrl+Win", [VK_LCONTROL, VK_LWIN]), ("Win+Space", [VK_LWIN, VK_SPACE])] {
            let (tx, rx) = std::sync::mpsc::channel();
            let key = TalkKey { pressed: Arc::new(move || { let _ = tx.send(()); }), released: Arc::new(|| {}) };
            crate::hotkey::register(text, key).unwrap();
            let press = |vk: VIRTUAL_KEY, up: bool| {
                let flags = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
                let input = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, dwFlags: flags, ..Default::default() } } };
                unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
                std::thread::sleep(Duration::from_millis(40));
            };
            for _ in 0..2 {
                press(keys[0], false);
                press(keys[1], false);
                press(keys[1], true);
                press(keys[0], true);
                rx.recv_timeout(Duration::from_secs(2)).unwrap_or_else(|_| panic!("{text} was not heard"));
            }
            assert!(rx.recv_timeout(Duration::from_millis(600)).is_err(), "{text} counted twice");
        }
    }
}
