//! SayDesk's own pointer that shows where it works, the ring that shows
//! where a thing is, and the "Paused" banner. The user's mouse is not
//! touched by any of this.
//!
//! It used to be a see-through window over the whole screen that was
//! shown for every click. Showing a window takes the keyboard away from
//! the app below, and painting the whole screen is slow. Now it is one
//! small window that is shown once, outside the screen, and from then
//! on only moves.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Weak};

use crate::AnnotationOverlay;

#[cfg(windows)]
#[allow(unused_imports)] // an example uses only a part
pub use win::{on_top, screen_at, own_window_in_front, window_below, work_area};
#[cfg(windows)]
use crate::notch::animations_off;

#[cfg(not(windows))]
mod plain {
    pub fn work_area() -> (i32, i32, i32, i32) { (0, 0, 1920, 1080) }
    pub fn screen_at(_: (i32, i32)) -> (i32, i32, i32, i32) { (0, 0, 1920, 1080) }
    pub fn on_top(_: &slint::Window, _: bool) {}
    pub fn window_below() -> (isize, [i32; 4]) { (0, [0; 4]) }
    pub fn own_window_in_front() -> bool { false }
    pub fn animations_off() -> bool { false }
}
#[cfg(not(windows))]
pub use plain::*;

/// Far outside every screen.
pub const AWAY: i32 = -30_000;
const WIDTH: f32 = 480.0;
const HEIGHT: f32 = 220.0;

#[derive(Default)]
struct Pointer {
    overlay: Option<Weak<AnnotationOverlay>>,
    captions: Option<Weak<AnnotationOverlay>>,
    caption_timer: slint::Timer,
    timer: slint::Timer,
    glide: slint::Timer,
    showing: bool,
    /// Where the tip of the pointer is, while it shows.
    tip: Option<(i32, i32)>,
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

pub fn move_to(window: &slint::Window, x: i32, y: i32) {
    window
        .set_position(slint::WindowPosition::Physical(slint::PhysicalPosition::new(x, y)));
}

/// Call once, on the window thread.
pub fn attach(overlay: &AnnotationOverlay) {
    POINTER.with(|p| p.borrow_mut().overlay = Some(overlay.as_weak()));
    prepare(overlay, false);
}

/// Show a window of ours outside the screen, so that later it only has
/// to move. It never takes the keyboard.
pub fn prepare<T: ComponentHandle + 'static>(overlay: &T, clickable: bool) {
    move_to(overlay.window(), AWAY, AWAY);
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
                    if clickable {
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
    prepare(view, false);
}

fn caption_window() -> Option<AnnotationOverlay> {
    POINTER.with(|p| p.borrow().captions.as_ref().and_then(|v| v.upgrade()))
}

pub fn clear_caption() {
    POINTER.with(|p| p.borrow().caption_timer.stop());
    if let Some(view) = caption_window() {
        view.set_caption("".into());
        move_to(view.window(), AWAY, AWAY);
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
    move_to(view.window(), x, y);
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
        p.glide.stop();
        p.showing = false;
        p.tip = None;
    });
    with(|overlay| {
        overlay.set_show_marker(false);
        overlay.set_pressing(false);
        if !overlay.get_paused() {
            move_to(overlay.window(), AWAY, AWAY);
        }
    });
}

/// The job is over: the pointer goes, "here it is" stays its time.
pub fn finished() {
    let mut working = false;
    with(|overlay| working = overlay.get_acting());
    if working && POINTER.with(|p| p.borrow().showing) {
        hide_after(Duration::from_millis(500));
    }
}

fn hide_after(time: Duration) {
    POINTER.with(|p| {
        p.borrow().timer.start(slint::TimerMode::SingleShot, time, hide_mark);
    });
}

fn hide_mark() {
    POINTER.with(|p| {
        let mut p = p.borrow_mut();
        p.glide.stop();
        p.showing = false;
        p.tip = None;
    });
    with(|overlay| {
        overlay.set_show_marker(false);
        overlay.set_pressing(false);
        if !overlay.get_paused() {
            move_to(overlay.window(), AWAY, AWAY);
        }
    });
}

/// Put the tip (or the middle of the ring) on this place.
fn put(overlay: &AnnotationOverlay, at: (i32, i32)) {
    let scale = overlay.window().scale_factor().max(0.5);
    let size = ((WIDTH * scale) as i32, (HEIGHT * scale) as i32);
    let (x, y, ring_x, ring_y) = layout(at, size, screen_at(at));
    overlay.set_ring_x(ring_x as f32 / scale);
    overlay.set_ring_y(ring_y as f32 / scale);
    move_to(overlay.window(), x, y);
}

/// How long the pointer needs for this way: quick, but the eye can
/// follow it.
fn travel_time(from: (i32, i32), to: (i32, i32)) -> Duration {
    let far = ((to.0 - from.0) as f64).hypot((to.1 - from.1) as f64);
    Duration::from_millis((140.0 + far * 0.18).min(320.0) as u64)
}

/// Fast at first, slow at the end.
fn on_the_way(from: (i32, i32), to: (i32, i32), part: f64) -> (i32, i32) {
    let done = 1.0 - (1.0 - part.clamp(0.0, 1.0)).powi(3);
    let step = |a: i32, b: i32| a + ((b - a) as f64 * done).round() as i32;
    (step(from.0, to.0), step(from.1, to.1))
}

/// Mark a place. `acting`: SayDesk presses or writes here, so its
/// pointer goes there; otherwise a ring stays until it was found.
pub fn mark(at: (i64, i64), label: &str, acting: bool) {
    with(|overlay| {
        if overlay.get_paused() { return; }
        let at = (at.0 as i32, at.1 as i32);
        let before = POINTER.with(|p| {
            let mut p = p.borrow_mut();
            p.glide.stop();
            p.showing = true;
            std::mem::replace(&mut p.tip, acting.then_some(at))
        });
        overlay.set_pressing(false);
        overlay.set_acting(acting);
        overlay.set_label(label.into());
        if acting && !animations_off() {
            // From where it was, or from close by the first time.
            let from = before.unwrap_or((at.0 + 70, at.1 + 90));
            put(overlay, from);
            overlay.set_show_marker(true);
            glide(from, at);
        } else {
            overlay.set_show_marker(false);
            put(overlay, at);
            overlay.set_show_marker(true);
            overlay.set_pressing(acting);
        }
        on_top(overlay.window(), false);
        // Between two steps it stays: it is the same pointer.
        hide_after(Duration::from_secs(6));
    });
}

fn glide(from: (i32, i32), to: (i32, i32)) {
    let (began, time) = (Instant::now(), travel_time(from, to));
    POINTER.with(|p| {
        p.borrow().glide.start(slint::TimerMode::Repeated, Duration::from_millis(16), move || {
            let part = began.elapsed().as_secs_f64() / time.as_secs_f64();
            with(|overlay| put(overlay, on_the_way(from, to, part)));
            if part < 1.0 {
                return;
            }
            with(|overlay| overlay.set_pressing(true));
            POINTER.with(|p| {
                p.borrow().glide.start(
                    slint::TimerMode::SingleShot,
                    Duration::from_millis(260),
                    || with(|overlay| overlay.set_pressing(false)),
                );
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
            overlay.window(),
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
            move_to(overlay.window(), AWAY, AWAY);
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

    /// Windows shows a layered window only after it was told how solid it
    /// is. Without this the drawing was in its place, let clicks
    /// through, and nobody could see it.
    unsafe fn let_it_show(handle: HWND) {
        // SAFETY: the caller has a live window of this thread.
        unsafe {
            let _ = SetLayeredWindowAttributes(
                handle,
                windows::Win32::Foundation::COLORREF(0),
                255,
                LWA_ALPHA,
            );
        }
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
            let_it_show(handle);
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
            let_it_show(handle);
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

    /// The app in front and its place. Our own small windows never come
    /// to the front.
    pub fn window_below() -> (isize, [i32; 4]) {
        let mut rect = windows::Win32::Foundation::RECT::default();
        // SAFETY: `rect` outlives the call.
        unsafe {
            let front = GetForegroundWindow();
            let _ = GetWindowRect(front, &mut rect);
            (front.0 as isize, [rect.left, rect.top, rect.right, rect.bottom])
        }
    }

    /// Does the user look at a window of SayDesk?
    pub fn own_window_in_front() -> bool {
        let mut process = 0;
        // SAFETY: `process` outlives the call.
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut process));
        }
        process == std::process::id()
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
    use super::{layout, on_the_way, travel_time};

    #[test]
    fn the_mark_stays_on_the_screen() {
        let (size, screen) = ((480, 220), (0, 0, 1920, 1080));
        assert_eq!(layout((960, 540), size, screen), (720, 430, 240, 110));
        assert_eq!(layout((5, 3), size, screen), (0, 0, 5, 3));
        assert_eq!(layout((1915, 1078), size, screen), (1440, 860, 475, 218));
        // A second screen on the left.
        assert_eq!(layout((-1900, 20), size, (-1920, 0, 1920, 1080)), (-1920, 0, 20, 20));
    }

    #[test]
    fn the_pointer_starts_and_ends_exactly_and_is_never_slow() {
        let (from, to) = ((10, 20), (1500, 900));
        assert_eq!(on_the_way(from, to, 0.0), from);
        assert_eq!(on_the_way(from, to, 1.0), to);
        assert_eq!(on_the_way(from, to, 3.0), to, "a late tick does not overshoot");
        assert!(on_the_way(from, to, 0.5).0 > 1200, "most of the way comes first");
        assert!(travel_time(from, to).as_millis() <= 320);
        assert!(travel_time(from, from).as_millis() >= 140);
    }
}
