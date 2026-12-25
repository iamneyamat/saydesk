//! Configurable global hotkey for desk mode push-to-talk.
//!
//! Windows: RegisterHotKey on a dedicated message-loop thread. A tap
//! toggles listening. Keeping the key down is hold-to-talk: the thread
//! that got the hotkey watches that one key until it is let go, so no
//! keyboard hook is needed. Other platforms: honest stub.
//!
//! Esc x2 stop: no keyboard hook and Esc is never stolen from other
//! apps. On Windows a light GetAsyncKeyState poll watches for Esc
//! presses; the callback decides (only while a task/live session
//! runs, and the floating bar's own Esc handling is de-duplicated
//! against it in main.rs). Elsewhere only the focused bar sees Esc.

use std::sync::Arc;

pub type HotkeyCallback = Arc<dyn Fn() + Send + Sync>;

/// Kept down at least this long, it was hold-to-talk and not a tap.
pub const HOLD_AFTER: std::time::Duration = std::time::Duration::from_millis(400);

#[derive(Clone)]
pub struct TalkKey {
    /// On each press, at once.
    pub pressed: HotkeyCallback,
    /// When the key is let go after being held.
    pub released: HotkeyCallback,
}

/// Parse e.g. "Ctrl+Shift+Space" into (modifiers, virtual-key code).
/// Modifier bits match Win32 MOD_* values.
pub fn parse_hotkey(text: &str) -> Result<(u32, u32), String> {
    let mut mods = 0u32;
    let mut key: Option<u32> = None;
    for part in text.split('+') {
        let part = part.trim().to_lowercase();
        if key.is_some() && !matches!(part.as_str(),
            "ctrl" | "control" | "alt" | "shift" | "win" | "windows" | "super")
        {
            return Err("Choose one main key with your modifiers.".into());
        }
        match part.as_str() {
            "ctrl" | "control" => mods |= 0x0002, // MOD_CONTROL
            "alt" => mods |= 0x0001,              // MOD_ALT
            "shift" => mods |= 0x0004,            // MOD_SHIFT
            "win" | "windows" | "super" => mods |= 0x0008, // MOD_WIN
            "space" => key = Some(0x20),
            "enter" => key = Some(0x0D),
            "tab" => key = Some(0x09),
            "esc" | "escape" => key = Some(0x1B),
            other if other.len() == 1 => {
                let c = other.chars().next().unwrap();
                if c.is_ascii_alphanumeric() {
                    key = Some(c.to_ascii_uppercase() as u32);
                } else {
                    return Err(format!("Hotkey key \"{other}\" is not supported."));
                }
            }
            other if other.starts_with('f') && other.len() <= 3 => {
                match other[1..].parse::<u32>() {
                    Ok(n) if (1..=12).contains(&n) => key = Some(0x70 + n - 1),
                    _ => return Err(format!("Hotkey key \"{other}\" is not supported.")),
                }
            }
            other => return Err(format!("Hotkey part \"{other}\" is not understood.")),
        }
    }
    match key {
        // A bare key (just "Space") would steal that key from every
        // app on the PC. Require a modifier.
        Some(_) if mods == 0 => Err(
            "Hotkey needs Ctrl, Alt, Shift or Win too, for example Ctrl+Shift+Space."
                .into(),
        ),
        Some(k) => Ok((mods, k)),
        None => Err("Hotkey needs a main key, for example Ctrl+Shift+Space.".into()),
    }
}

/// Register the hotkey in place of the one before it. Returns a status
/// line for the UI. When the new one is taken, the old one stays.
pub fn register(text: &str, key: TalkKey) -> Result<String, String> {
    let (mods, vk) = parse_hotkey(text)?;
    #[cfg(windows)]
    {
        windows_impl::register(mods, vk, key)?;
        Ok(format!(
            "Hotkey {text} is on. Hold it while you talk, or press once to start and again to stop."
        ))
    }
    #[cfg(not(windows))]
    {
        let _ = (mods, vk, key);
        Err(
            "Global hotkey works in the Windows app. On this test build, use the mic button."
                .into(),
        )
    }
}

#[cfg(windows)]
mod windows_impl {
    use super::{TalkKey, HOLD_AFTER};
    use std::sync::Mutex;
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetMessageW, PostThreadMessageW, MSG, WM_HOTKEY, WM_QUIT,
    };

    struct Active {
        mods: u32,
        vk: u32,
        quitting: std::sync::Arc<std::sync::atomic::AtomicBool>,
        thread: u32,
        running: JoinHandle<()>,
    }

    static ACTIVE: Mutex<Option<Active>> = Mutex::new(None);

    #[cfg(test)]
    pub(super) fn check_active_callback() {
        let active = ACTIVE.lock().unwrap();
        let thread = active.as_ref().unwrap().thread;
        unsafe { PostThreadMessageW(thread, WM_HOTKEY, WPARAM(1), LPARAM(0)) }.unwrap();
    }

    pub fn register(mods: u32, vk: u32, key: TalkKey) -> Result<(), String> {
        let mut active = ACTIVE.lock().unwrap();
        if active.as_ref().is_some_and(|a| (a.mods, a.vk) == (mods, vk) && !a.running.is_finished()) {
            return Ok(());
        }
        // Reserve first. A conflict must never drop the working binding.
        let new = start(mods, vk, key)?;
        if let Some(old) = active.replace(new) {
            old.quitting.store(true, std::sync::atomic::Ordering::Release);
            // SAFETY: plain message to a thread of this process.
            let _ = unsafe { PostThreadMessageW(old.thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
            let _ = old.running.join();
        }
        Ok(())
    }

    fn start(mods: u32, vk: u32, key: TalkKey) -> Result<Active, String> {
        let (tx, rx) = std::sync::mpsc::channel::<Result<u32, String>>();
        let mine = key;
        let quitting = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop = quitting.clone();
        let running = std::thread::spawn(move || unsafe {
            // MOD_NOREPEAT (0x4000): one event per physical press.
            // No window: hotkey messages go to this thread's queue,
            // which GetMessageW below pumps.
            let result = RegisterHotKey(
                None,
                1,
                HOT_KEY_MODIFIERS(mods | 0x4000),
                vk,
            );
            match result {
                Ok(()) => {
                    let _ = tx.send(Ok(GetCurrentThreadId()));
                }
                Err(error) => {
                    let _ = tx.send(Err(format!("Windows could not register the shortcut. {error}")));
                    return;
                }
            }
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                if msg.message == WM_HOTKEY {
                    let down_since = Instant::now();
                    (mine.pressed)();
                    while GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0
                        && !stop.load(std::sync::atomic::Ordering::Acquire)
                        && down_since.elapsed() < Duration::from_secs(120)
                    {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    if down_since.elapsed() >= HOLD_AFTER {
                        (mine.released)();
                    }
                }
            }
            let _ = UnregisterHotKey(None, 1);
        });
        let thread = rx
            .recv()
            .unwrap_or_else(|_| Err("Hotkey could not start.".into()))?;
        Ok(Active { mods, vk, quitting, thread, running })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hotkeys() {
        assert_eq!(parse_hotkey("Ctrl+Shift+Space").unwrap(), (0x0006, 0x20));
        assert_eq!(parse_hotkey("alt+f9").unwrap(), (0x0001, 0x78));
        assert!(parse_hotkey("Ctrl+Shift").is_err());
        assert!(parse_hotkey("Space").is_err());
        assert!(parse_hotkey("Ctrl+Banana").is_err());
        assert!(parse_hotkey("Ctrl+A+Space").is_err());
    }

    #[cfg(windows)]
    #[test]
    fn a_new_hotkey_replaces_the_old_one_at_once() {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            HOT_KEY_MODIFIERS, RegisterHotKey, UnregisterHotKey,
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let key = TalkKey {
            pressed: Arc::new(move || { let _ = tx.send(()); }),
            released: Arc::new(|| {}),
        };
        // Rare keys, so nothing on this PC has them.
        register("Ctrl+Alt+Shift+F11", key.clone()).unwrap();
        register("Ctrl+Alt+Shift+F11", key.clone()).expect("the same keys again");
        register("Ctrl+Alt+Shift+F10", key.clone()).unwrap();
        // A conflict must keep the old callback alive. Only exercise
        // this test thread and its own listener, never the real mic.
        unsafe { RegisterHotKey(None, 45, HOT_KEY_MODIFIERS(7), 0x7a) }.unwrap();
        let conflict = register("Ctrl+Alt+Shift+F11", key.clone());
        unsafe { UnregisterHotKey(None, 45) }.unwrap();
        assert!(conflict.is_err());
        windows_impl::check_active_callback();
        rx.recv_timeout(std::time::Duration::from_secs(2)).expect("old shortcut still dispatches");
        // The old keys are free: they can be taken again.
        register("Ctrl+Alt+Shift+F11", key).unwrap();
    }
}

/// Watch for physical Esc presses (Windows poll, no hook, Esc still
/// reaches every app). `on_escape` runs on each press edge; the
/// caller counts a double press and only acts while work runs.
/// Returns false where polling is not available.
pub fn watch_escape(on_escape: HotkeyCallback) -> bool {
    #[cfg(windows)]
    {
        std::thread::spawn(move || {
            use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
            let mut was_down = false;
            loop {
                let down = unsafe { GetAsyncKeyState(0x1B) } & (0x8000u16 as i16) != 0;
                if down && !was_down {
                    on_escape();
                }
                was_down = down;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        });
        true
    }
    #[cfg(not(windows))]
    {
        let _ = on_escape;
        false
    }
}
