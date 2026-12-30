//! Things that may exist only once for the person signed in to this PC:
//! the running app, and a question that is waiting for an answer.
//!
//! Two copies of the app would fight over the phone port, the talk key
//! and the tray. The second one asks the first to show itself instead.

/// Held while the app runs.
pub const APP: &str = "Local\\SayDesk.App";
/// Held by the approval window (ask.rs) while it is on the screen.
pub const QUESTION: &str = "Local\\SayDesk.Question";
#[cfg(windows)]
const SHOW: &str = "Local\\SayDesk.Show";

/// A name taken in Windows. Given back when the program ends, however
/// it ends.
pub struct Claim {
    #[cfg(windows)]
    _handle: Owned,
}

#[cfg(windows)]
struct Owned(windows::Win32::Foundation::HANDLE);
#[cfg(windows)]
impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the handle was opened here and is closed once.
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}
// SAFETY: a kernel handle may be used and closed from any thread.
#[cfg(windows)]
unsafe impl Send for Owned {}

/// Take a name. None when another program holds it already.
#[cfg(windows)]
pub fn claim(name: &str) -> Option<Claim> {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    // SAFETY: the name outlives the call; the handle is owned below.
    let handle = unsafe { CreateMutexW(None, false, &HSTRING::from(name)) }.ok()?;
    let taken = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let handle = Owned(handle);
    (!taken).then_some(Claim { _handle: handle })
}
#[cfg(not(windows))]
pub fn claim(_name: &str) -> Option<Claim> {
    Some(Claim {})
}

/// Does any program hold this name?
#[cfg(windows)]
pub fn held(name: &str) -> bool {
    use windows::core::HSTRING;
    use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
    // SAFETY: the name outlives the call; the handle is closed at once.
    match unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &HSTRING::from(name)) } {
        Ok(handle) => {
            drop(Owned(handle));
            true
        }
        Err(_) => false,
    }
}
#[cfg(not(windows))]
pub fn held(_name: &str) -> bool {
    false
}

#[cfg(windows)]
fn show_event() -> Option<Owned> {
    use windows::core::HSTRING;
    use windows::Win32::System::Threading::CreateEventW;
    // SAFETY: the name outlives the call. Opens it when it exists.
    unsafe { CreateEventW(None, false, false, &HSTRING::from(SHOW)) }.ok().map(Owned)
}

/// Ask the copy that is already running to come to the front.
pub fn show_the_other() {
    #[cfg(windows)]
    if let Some(event) = show_event() {
        use windows::Win32::System::Threading::SetEvent;
        use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};
        // SAFETY: a live event handle. The person just started this
        // copy, so it may pass its right to be in front to the other.
        unsafe {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let _ = SetEvent(event.0);
        }
    }
}

/// Call `show` each time another copy of the app was started.
pub fn on_show(show: impl Fn() + Send + 'static) {
    #[cfg(windows)]
    if let Some(event) = show_event() {
        std::thread::spawn(move || {
            use windows::Win32::Foundation::WAIT_OBJECT_0;
            use windows::Win32::System::Threading::{WaitForSingleObject, INFINITE};
            let event = event;
            // SAFETY: the handle lives as long as this thread.
            while unsafe { WaitForSingleObject(event.0, INFINITE) } == WAIT_OBJECT_0 {
                show();
            }
        });
    }
    #[cfg(not(windows))]
    drop(show);
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_name_can_be_held_once() {
        let name = format!("Local\\SayDesk.Test.{}", std::process::id());
        assert!(!held(&name));
        let first = claim(&name);
        assert!(first.is_some() && held(&name));
        assert!(claim(&name).is_none(), "the second one must not get it");
        assert!(held(&name), "a failed second try must not free it");
        drop(first);
        assert!(!held(&name) && claim(&name).is_some());
    }
}
