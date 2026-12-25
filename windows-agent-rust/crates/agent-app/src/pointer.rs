//! The mark that shows where SayDesk is about to click, or where a
//! thing is, and the "Paused" banner.
//!
//! It used to be a see-through window over the whole screen that was
//! shown for every click. Showing a window takes the keyboard away from
//! the app below, and painting the whole screen is slow. Now it is one
//! small window that is shown once, outside the screen, and from then
//! on only moves.

use std::cell::RefCell;
use std::time::Duration;

use slint::{ComponentHandle, Weak};

use crate::AnnotationOverlay;

#[cfg(windows)]
#[allow(unused_imports)]
pub use win::work_area;
#[cfg(not(windows))]
pub fn work_area() -> (i32,i32,i32,i32) { (0,0,1920,1080) }

/// Far outside every screen.
const AWAY: i32 = -30_000;
const WIDTH: f32 = 480.0;
const HEIGHT: f32 = 220.0;

#[derive(Default)]
struct Pointer {
    overlay: Option<Weak<AnnotationOverlay>>,
    captions: Option<Weak<AnnotationOverlay>>,
    caption_timer: slint::Timer,
    timer: slint::Timer,
    showing: bool,
}

thread_local! {
    static POINTER: RefCell<Pointer> = RefCell::new(Pointer::default());
}

/// Where the window goes and where the ring is inside it, so that the
/// window never leaves the screen. All in real pixels.
fn layout(at: (i32, i32), size: (i32, i32), screen: (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
    let (left, top, width, height) = screen;
    let x = (at.0 - size.0 / 2).min(left + width - size.0).max(left);
    let y = (at.1 - size.1 / 2).min(top + height - size.1).max(top);
    (x, y, at.0 - x, at.1 - y)
}

fn with(f: impl FnOnce(&AnnotationOverlay)) {
    let overlay = POINTER.with(|p| p.borrow().overlay.as_ref().and_then(|o| o.upgrade()));
    if let Some(overlay) = overlay {
        f(&overlay);
    }
}

fn move_to(overlay: &AnnotationOverlay, x: i32, y: i32) {
    overlay
        .window()
        .set_position(slint::WindowPosition::Physical(slint::PhysicalPosition::new(x, y)));
}

/// Call once, on the window thread.
pub fn attach(overlay: &AnnotationOverlay) {
    POINTER.with(|p| p.borrow_mut().overlay = Some(overlay.as_weak()));
    prepare_overlay(overlay);
}

fn prepare_overlay(overlay: &AnnotationOverlay) {
    move_to(overlay, AWAY, AWAY);
    #[cfg(windows)]
    let before = win::front();
    let _ = overlay.show();
    // The window exists once the event loop has seen it.
    #[cfg(windows)]
    for later in [50, 400, 1_000] {
        let weak = overlay.as_weak();
        slint::Timer::single_shot(Duration::from_millis(later), move || {
            if let Some(overlay) = weak.upgrade() {
                if later == 50 || !win::is_prepared(overlay.window()) {
                    win::prepare(overlay.window(), before);
                    if overlay.get_paused() {
                        win::on_top(overlay.window(), true);
                    }
                }
                win::give_back(before);
            }
        });
    }
}

/// Keep captions separate so marking a click never loses an answer.
pub fn attach_caption(view: &AnnotationOverlay) {
    view.set_caption_window(true);
    POINTER.with(|p| p.borrow_mut().captions = Some(view.as_weak()));
    prepare_overlay(view);
}

fn caption_window() -> Option<AnnotationOverlay> {
    POINTER.with(|p| p.borrow().captions.as_ref().and_then(|v| v.upgrade()))
}

pub fn clear_caption() {
    POINTER.with(|p| p.borrow().caption_timer.stop());
    if let Some(view) = caption_window() {
        view.set_caption("".into());
        move_to(&view, AWAY, AWAY);
    }
}

pub fn caption(line: &str) {
    let Some(view) = caption_window() else { return };
    if line.trim().is_empty() { return; }
    #[cfg(windows)]
    if !win::is_prepared(view.window()) {
        win::prepare(view.window(), win::front());
    }
    #[cfg(windows)]
    let (left, top, width, height) = win::work_area();
    #[cfg(not(windows))]
    let (left, top, width, height) = (0, 0, 1920, 1080);
    let scale = view.window().scale_factor();
    let x = left + (width - (WIDTH * scale) as i32) / 2;
    let y = top + height - ((HEIGHT + 24.0) * scale) as i32;
    move_to(&view, x, y);
    #[cfg(windows)]
    win::on_top(view.window(), false);
    view.set_caption(line.into());
    POINTER.with(|p| p.borrow().caption_timer.start(
        slint::TimerMode::SingleShot, Duration::from_secs(10), clear_caption,
    ));
}

pub fn clear() {
    clear_caption();
    POINTER.with(|p| {
        let mut p = p.borrow_mut();
        p.timer.stop();
        p.showing = false;
    });
    with(|overlay| {
        overlay.set_show_marker(false);
        if !overlay.get_paused() {
            move_to(overlay, AWAY, AWAY);
        }
    });
}

/// Mark a place. `acting`: a click is happening here, so only a short
/// flash; otherwise it stays long enough to be found.
pub fn mark(at: (i64, i64), label: &str, acting: bool) {
    with(|overlay| {
        if overlay.get_paused() { return; }
        let scale = overlay.window().scale_factor().max(0.5);
        let size = ((WIDTH * scale) as i32, (HEIGHT * scale) as i32);
        let at = (at.0 as i32, at.1 as i32);
        #[cfg(windows)]
        let screen = win::screen_at(at);
        #[cfg(not(windows))]
        let screen = (0, 0, 1920, 1080);
        let (x, y, ring_x, ring_y) = layout(at, size, screen);
        overlay.set_ring_x(ring_x as f32 / scale);
        overlay.set_ring_y(ring_y as f32 / scale);
        overlay.set_acting(acting);
        overlay.set_label(label.into());
        overlay.set_paused(false);
        overlay.set_show_marker(false);
        move_to(overlay, x, y);
        overlay.set_show_marker(true);
        #[cfg(windows)]
        win::on_top(overlay.window(), false);
        POINTER.with(|p| {
            let mut p = p.borrow_mut();
            p.showing = true;
            let stay = if acting { 1_200 } else { 6_000 };
            p.timer.start(slint::TimerMode::SingleShot, Duration::from_millis(stay), || {
                with(|overlay| {
                    overlay.set_show_marker(false);
                    if !overlay.get_paused() {
                        move_to(overlay, AWAY, AWAY);
                    }
                });
                POINTER.with(|p| p.borrow_mut().showing = false);
            });
        });
    });
}

/// "Paused" with a Resume button, near the top of the screen.
pub fn paused(reason: &str) {
    clear();
    with(|overlay| {
        let scale = overlay.window().scale_factor().max(0.5);
        #[cfg(windows)]
        let (left, top, width, _) = win::screen_at((1, 1));
        #[cfg(not(windows))]
        let (left, top, width) = (0, 0, 1920);
        overlay.set_show_marker(false);
        overlay.set_paused(true);
        overlay.set_paused_reason(reason.into());
        // Below the notch.
        move_to(
            overlay,
            left + (width - (WIDTH * scale) as i32) / 2,
            top + (120.0 * scale) as i32,
        );
        #[cfg(windows)]
        win::on_top(overlay.window(), true);
    });
}

pub fn resumed() {
    with(|overlay| {
        overlay.set_paused(false);
        if !POINTER.with(|p| p.borrow().showing) {
            move_to(overlay, AWAY, AWAY);
        }
        #[cfg(windows)]
        win::on_top(overlay.window(), false);
    });
}

#[cfg(windows)]
mod win {
    use windows::Win32::Foundation::{HWND, POINT};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::*;

    pub fn front() -> isize {
        // SAFETY: no arguments.
        unsafe { GetForegroundWindow() }.0 as isize
    }

    /// Never the front window, never on the taskbar, never in pictures.
    pub fn prepare(window: &slint::Window, before: isize) {
        let Some(handle) = crate::notch::handle_of(window) else { return };
        // SAFETY: a live window of this thread; all calls only change
        // how it is shown.
        unsafe {
            let _ = ShowWindow(handle, SW_HIDE);
            crate::notch::remove_frame(handle);
            let style = GetWindowLongPtrW(handle, GWL_EXSTYLE);
            SetWindowLongPtrW(
                handle,
                GWL_EXSTYLE,
                (style
                    | (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT).0
                        as isize)
                    & !(WS_EX_APPWINDOW.0 as isize),
            );
            let _ = SetWindowDisplayAffinity(handle, WDA_EXCLUDEFROMCAPTURE);
            let _ = ShowWindow(handle, SW_SHOWNOACTIVATE);
            let before = HWND(before as *mut _);
            if GetForegroundWindow() == handle && !before.0.is_null() && before != handle {
                let _ = SetForegroundWindow(before);
            }
        }
    }

    /// Does the window still have the style that `prepare` gave it?
    pub fn is_prepared(window: &slint::Window) -> bool {
        let Some(handle) = crate::notch::handle_of(window) else { return true };
        let wanted = (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0 as isize;
        // SAFETY: a live window of this thread.
        let style = unsafe { GetWindowLongPtrW(handle, GWL_EXSTYLE) };
        let frame = unsafe { GetWindowLongPtrW(handle, GWL_STYLE) };
        style & wanted == wanted && style & WS_EX_APPWINDOW.0 as isize == 0
            && frame & WS_CAPTION.0 as isize == 0
    }

    /// The keyboard goes back to the app that had it, if a small window
    /// of ours (never the main one) has it now.
    pub fn give_back(before: isize) {
        let before = HWND(before as *mut _);
        // SAFETY: only questions about windows; `owner` outlives the call.
        unsafe {
            let front = GetForegroundWindow();
            let mut owner = 0u32;
            GetWindowThreadProcessId(front, Some(&mut owner));
            let small = GetWindowLongPtrW(front, GWL_EXSTYLE) & WS_EX_TOOLWINDOW.0 as isize != 0;
            if owner == std::process::id() && small && !before.0.is_null() && before != front {
                let _ = SetForegroundWindow(before);
            }
        }
    }

    /// Above everything. Clicks go through it unless it has a button.
    pub fn on_top(window: &slint::Window, clickable: bool) {
        let Some(handle) = crate::notch::handle_of(window) else { return };
        // SAFETY: as above.
        unsafe {
            let style = GetWindowLongPtrW(handle, GWL_EXSTYLE);
            // All of it again: the window toolkit writes its own back.
            let ours = (style
                | (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT).0
                    as isize)
                & !(WS_EX_APPWINDOW.0 as isize);
            let wanted = if clickable { ours & !(WS_EX_TRANSPARENT.0 as isize) } else { ours };
            if wanted != style {
                SetWindowLongPtrW(handle, GWL_EXSTYLE, wanted);
            }
            let _ = SetWindowPos(
                handle,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    pub fn work_area() -> (i32, i32, i32, i32) {
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        unsafe {
            let monitor = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTONEAREST);
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                return screen_at((0, 0));
            }
        }
        let r = info.rcWork;
        (r.left, r.top, r.right - r.left, r.bottom - r.top)
    }

    /// Left, top, width, height of the screen this place is on.
    pub fn screen_at((x, y): (i32, i32)) -> (i32, i32, i32, i32) {
        let mut info =
            MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        // SAFETY: `info` outlives the call and knows its size.
        unsafe {
            let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                return (0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            }
        }
        let r = info.rcMonitor;
        (r.left, r.top, r.right - r.left, r.bottom - r.top)
    }
}

#[cfg(test)]
mod tests {
    use super::layout;

    #[test]
    fn the_mark_stays_on_the_screen() {
        let (size, screen) = ((480, 220), (0, 0, 1920, 1080));
        assert_eq!(layout((960, 540), size, screen), (720, 430, 240, 110));
        assert_eq!(layout((5, 3), size, screen), (0, 0, 5, 3));
        assert_eq!(layout((1915, 1078), size, screen), (1440, 860, 475, 218));
        // A second screen on the left.
        assert_eq!(layout((-1900, 20), size, (-1920, 0, 1920, 1080)), (-1920, 0, 20, 20));
    }
}
