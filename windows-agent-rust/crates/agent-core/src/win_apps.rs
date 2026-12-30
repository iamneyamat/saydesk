//! App windows on Windows: find them by the name a person would say,
//! bring one to the front, close, minimize or maximize it, and check
//! that it really happened before saying so.
//!
//! Matching uses the program name and the window title, so Store apps
//! (Calculator, Settings) that share one host program are found too.

use crate::app_launch::{compact_key, resolve_known_app};
use std::time::{Duration, Instant};
use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentProcessId, GetCurrentThreadId, OpenProcess,
    QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumWindows, GetForegroundWindow, GetWindow, GetWindowLongW, GetWindowRect, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, IsZoomed, PostMessageW,
    SetForegroundWindow, ShowWindow, GWL_EXSTYLE, GW_OWNER, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE,
    SW_SHOW, WM_CLOSE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

#[derive(Debug, Clone)]
pub struct AppWindow {
    handle: isize,
    pub title: String,
    /// Program name without ".exe", as Windows spells it.
    pub program: String,
    own: bool,
}

impl AppWindow {
    fn hwnd(&self) -> HWND {
        HWND(self.handle as *mut core::ffi::c_void)
    }
    pub fn id(&self) -> isize {
        self.handle
    }
    /// Left, top, width, height in screen pixels.
    pub fn rect(&self) -> Option<(i64, i64, i64, i64)> {
        let mut r = windows::Win32::Foundation::RECT::default();
        // SAFETY: `r` outlives the call; a closed window is an error.
        unsafe { GetWindowRect(self.hwnd(), &mut r) }.ok()?;
        Some((r.left as i64, r.top as i64, (r.right - r.left) as i64, (r.bottom - r.top) as i64))
    }
    /// What to call it in a message: "Notepad", "Photoshop".
    pub fn label(&self) -> String {
        let tail = title_end(&self.title);
        if !tail.is_empty() && tail.chars().count() <= 40 {
            tail.to_string()
        } else {
            self.program.clone()
        }
    }
}

/// "hello.txt - Notepad" -> "Notepad": programs put their name last.
fn title_end(title: &str) -> &str {
    [" - ", " – ", " — "].iter().fold(title, |t, sep| t.rsplit(sep).next().unwrap_or(t)).trim()
}

/// Program name for a process id, without starting a helper program.
pub fn program_of(pid: u32) -> String {
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buffer = [0u16; 1024];
        let mut len = buffer.len() as u32;
        let done = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buffer.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(process);
        if done.is_err() {
            return String::new();
        }
        let path = String::from_utf16_lossy(&buffer[..len as usize]);
        let file = path.rsplit('\\').next().unwrap_or("").to_string();
        let lower = file.to_lowercase();
        lower.strip_suffix(".exe").map_or(file.clone(), |s| file[..s.len()].to_string())
    }
}

fn read_window(hwnd: HWND) -> Option<AppWindow> {
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() || !IsWindowVisible(hwnd).as_bool() {
            return None;
        }
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.0.is_null());
        if owned || ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0 {
            return None;
        }
        // Store apps keep hidden ("cloaked") windows around.
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut core::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return None;
        }
        let mut title = [0u16; 512];
        let len = GetWindowTextW(hwnd, &mut title);
        if len <= 0 {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let program = program_of(pid);
        let title = String::from_utf16_lossy(&title[..len as usize]);
        if program.eq_ignore_ascii_case("explorer") && title == "Program Manager" {
            return None; // the desktop itself
        }
        Some(AppWindow {
            handle: hwnd.0 as isize,
            title,
            // Also when this is a second copy, started by an AI tool.
            own: pid == GetCurrentProcessId() || program.eq_ignore_ascii_case("saydesk"),
            program,
        })
    }
}

unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> BOOL {
    let list = unsafe { &mut *(list.0 as *mut Vec<HWND>) };
    list.push(hwnd);
    BOOL(1)
}

/// App windows, front one first. SayDesk's own are left out.
pub fn app_windows() -> Vec<AppWindow> {
    let mut handles: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut handles as *mut _ as isize));
    }
    handles.into_iter().filter_map(read_window).filter(|w| !w.own).collect()
}

/// Open menus and lists of a window: small windows of the same program
/// that lie in front of it.
pub fn popups_of(front: isize) -> Vec<isize> {
    let mut handles: Vec<HWND> = Vec::new();
    let mut popups = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut handles as *mut _ as isize));
        let mut program = 0u32;
        GetWindowThreadProcessId(HWND(front as *mut core::ffi::c_void), Some(&mut program));
        for hwnd in handles {
            if hwnd.0 as isize == front {
                break;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == program && IsWindowVisible(hwnd).as_bool() {
                popups.push(hwnd.0 as isize);
            }
        }
    }
    popups
}

/// Does this window belong to the app a person calls `name`?
/// Pure, so the rules can be tested without any window.
pub fn window_matches(name: &str, program: &str, title: &str) -> bool {
    let program_key = compact_key(program);
    let title_end = compact_key(title_end(title));
    // Store apps run inside a shared host; only the title tells.
    let hosted = program_key == "applicationframehost";
    if let Some(known) = resolve_known_app(name).filter(|r| !r.kind.is_phrase()) {
        let exe = known
            .app
            .exe
            .map(|e| compact_key(e.trim_end_matches(".exe").trim_end_matches(".EXE")))
            .unwrap_or_default();
        let canonical = compact_key(known.app.canonical);
        let names: Vec<String> = known.app.aliases.iter().map(|a| compact_key(a)).collect();
        // Every folder window is Explorer; that is what "file
        // explorer" means, and nothing else runs under that name.
        if !exe.is_empty() && program_key == exe {
            return true;
        }
        if program_key == canonical || (hosted && title_end == canonical) {
            return true;
        }
        return names.iter().any(|n| {
            n.chars().count() >= 4 && (*n == program_key || (hosted && *n == title_end))
        }) || (canonical == "calculator" && program_key == "calculatorapp")
            || (canonical == "microsoftteams" && program_key == "msteams")
            || (canonical == "settings" && program_key == "systemsettings")
            || (canonical == "whatsapp" && program_key.starts_with("whatsapp"));
    }
    let wanted = compact_key(name);
    if wanted.chars().count() < 3 {
        return program_key == wanted;
    }
    program_key == wanted
        || program_key.starts_with(&wanted)
        || title_end == wanted
        || (wanted.chars().count() >= 5 && title_end.contains(&wanted))
}

pub fn windows_of(name: &str) -> Vec<AppWindow> {
    app_windows()
        .into_iter()
        .filter(|w| window_matches(name, &w.program, &w.title))
        .collect()
}

pub use crate::elements::is_console;

pub fn is_console_window(window: isize) -> bool {
    let mut pid = 0u32;
    // SAFETY: `pid` outlives the call.
    unsafe { GetWindowThreadProcessId(HWND(window as *mut core::ffi::c_void), Some(&mut pid)) };
    is_console(&program_of(pid))
}

fn front_handle() -> isize {
    unsafe { GetForegroundWindow().0 as isize }
}

/// Is SayDesk itself in front (the user just typed a command in it)?
fn own_window_in_front() -> bool {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        pid == GetCurrentProcessId()
    }
}

/// The window the user means by "this": the one in front, or the one
/// right behind SayDesk while SayDesk is in front.
pub fn current_window() -> Option<AppWindow> {
    if !own_window_in_front() {
        if let Some(front) = unsafe { read_window(GetForegroundWindow()) } {
            return Some(front);
        }
    }
    app_windows().into_iter().find(|w| unsafe { !IsIconic(w.hwnd()).as_bool() })
}

/// Bring a window to the front and check that it got there. Windows
/// only lets the front program do this, so the two input queues are
/// joined for a moment.
pub fn bring_to_front(window: &AppWindow) -> bool {
    let hwnd = window.hwnd();
    let deadline = Instant::now() + Duration::from_millis(1200);
    loop {
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            if front_handle() == window.handle {
                return true;
            }
            let front = GetForegroundWindow();
            let me = GetCurrentThreadId();
            let other = GetWindowThreadProcessId(front, None);
            let joined = other != 0 && other != me && AttachThreadInput(me, other, true).as_bool();
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
            if joined {
                let _ = AttachThreadInput(me, other, false);
            }
        }
        std::thread::sleep(Duration::from_millis(60));
        if front_handle() == window.handle {
            return true;
        }
        if Instant::now() > deadline {
            return false;
        }
    }
}

/// Keys and text go to the window in front. When that is SayDesk's own
/// box, hand the front back to the app the user was in, so "write
/// hello" does not end up in SayDesk itself.
pub fn give_keys_to_user_app() -> Result<Option<AppWindow>, &'static str> {
    if !own_window_in_front() {
        return Ok(unsafe { read_window(GetForegroundWindow()) });
    }
    let Some(target) = current_window() else {
        return Err("No app is open to write in. Open one first, for example: open notepad.");
    };
    if bring_to_front(&target) {
        std::thread::sleep(Duration::from_millis(120));
        Ok(Some(target))
    } else {
        Err("Windows did not let me switch to your app. Click inside it once, then try again.")
    }
}

/// After starting an app: wait for its window and bring it forward.
/// `before` are the windows from before the start, so an app with an
/// unknown window name is still found by its new window.
pub fn wait_for_app(name: &str, before: &[AppWindow], limit: Duration) -> Option<AppWindow> {
    let deadline = Instant::now() + limit;
    let known = |w: &AppWindow| before.iter().any(|b| b.handle == w.handle);
    let started = Instant::now();
    loop {
        let now = app_windows();
        let matching: Vec<&AppWindow> =
            now.iter().filter(|w| window_matches(name, &w.program, &w.title)).collect();
        let fresh = matching.iter().find(|w| !known(w)).copied();
        // Apps that keep one window (Settings, WhatsApp) show the old
        // one again; give a new window a moment first.
        let reused = (started.elapsed() > Duration::from_millis(1500))
            .then(|| matching.first().copied())
            .flatten();
        let any_new = (started.elapsed() > Duration::from_millis(2500))
            .then(|| now.iter().find(|w| !known(w)))
            .flatten();
        if let Some(found) = fresh.or(reused).or(any_new) {
            bring_to_front(found);
            return Some(found.clone());
        }
        if Instant::now() > deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(120));
    }
}

/// After something was opened with one of these programs: wait for its
/// window and bring it forward. SayDesk itself is mostly in the
/// background (phone, voice), and Windows then leaves what it opens
/// behind the app in front.
pub fn follow(
    before: &[AppWindow],
    wanted: impl Fn(&AppWindow) -> bool,
    limit: Duration,
) -> Option<AppWindow> {
    let started = Instant::now();
    loop {
        let now: Vec<AppWindow> = app_windows().into_iter().filter(&wanted).collect();
        let waited = started.elapsed();
        let front = front_handle();
        // A new window, or a new tab: the title is another one.
        let changed = now
            .iter()
            .find(|w| !before.iter().any(|b| b.handle == w.handle && b.title == w.title));
        let found = changed
            .or_else(|| now.iter().find(|w| w.handle == front && waited > Duration::from_millis(300)))
            // The same page or place again: nothing to see from here.
            .or_else(|| now.first().filter(|_| waited > Duration::from_millis(1500)));
        if let Some(found) = found {
            bring_to_front(found);
            return Some(found.clone());
        }
        if waited > limit {
            return None;
        }
        std::thread::sleep(Duration::from_millis(80));
    }
}

pub enum Closed {
    All(usize),
    /// Asked to close, but still there (usually "save changes?").
    StillOpen(AppWindow),
}

/// Ask windows to close the way their X button does, then look. Never
/// ends a program by force: unsaved work gets its question.
pub fn close(windows: &[AppWindow]) -> Closed {
    for window in windows {
        unsafe {
            let _ = PostMessageW(Some(window.hwnd()), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
    let deadline = Instant::now() + Duration::from_millis(3000);
    loop {
        std::thread::sleep(Duration::from_millis(100));
        let left = windows.iter().find(|w| read_window(w.hwnd()).is_some());
        match left {
            None => return Closed::All(windows.len()),
            Some(window) if Instant::now() > deadline => {
                bring_to_front(window);
                return Closed::StillOpen(window.clone());
            }
            Some(_) => {}
        }
    }
}

pub fn minimize(window: &AppWindow) -> bool {
    unsafe {
        let _ = ShowWindow(window.hwnd(), SW_MINIMIZE);
        std::thread::sleep(Duration::from_millis(150));
        IsIconic(window.hwnd()).as_bool()
    }
}

pub fn maximize(window: &AppWindow) -> bool {
    bring_to_front(window);
    unsafe {
        let _ = ShowWindow(window.hwnd(), SW_MAXIMIZE);
        std::thread::sleep(Duration::from_millis(150));
        IsZoomed(window.hwnd()).as_bool()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_are_matched_the_way_people_name_apps() {
        for (name, program, title) in [
            ("chrome", "chrome", "YouTube - Google Chrome"),
            ("ক্রোম", "chrome", "New Tab - Google Chrome"),
            ("google chrome", "chrome", "New Tab - Google Chrome"),
            ("notepad", "Notepad", "*hello - Notepad"),
            ("nodepad", "Notepad", "Untitled - Notepad"),
            ("edge", "msedge", "Bing and 2 more pages - Microsoft Edge"),
            ("calculator", "ApplicationFrameHost", "Calculator"),
            ("settings", "ApplicationFrameHost", "Settings"),
            ("vs code", "Code", "main.rs - app - Visual Studio Code"),
            ("word", "WINWORD", "Letter.docx - Word"),
            ("file explorer", "explorer", "Downloads"),
            ("whatsapp", "WhatsApp", "WhatsApp"),
            ("photoshop", "Photoshop", "a.psd @ 100%"),
            ("anydesk", "AnyDesk", "AnyDesk"),
        ] {
            assert!(window_matches(name, program, title), "{name} should match {program} / {title}");
        }
        for (name, program, title) in [
            ("notepad", "chrome", "Notepad download - Google Chrome"),
            ("calculator", "ApplicationFrameHost", "Settings"),
            ("word", "chrome", "Word online - Google Chrome"),
            ("chrome", "Code", "chrome.rs - Visual Studio Code"),
            ("teams", "steam", "Steam"),
        ] {
            assert!(!window_matches(name, program, title), "{name} must not match {program} / {title}");
        }
    }
}
