//! Drives the notch (ui/notch.slint): what the mascot shows, where its
//! window is, and which part of that window is really there.
//!
//! Slint globals are separate for each window. The notch used to read
//! globals that were only set on the main window, so it never showed
//! "Listening", a pause or a yes/no question. Everything it shows now
//! goes straight to it from here.

use std::cell::RefCell;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Weak};

use crate::adapter::NotchFacts;
use crate::live::LiveState;
use crate::{AppState, FloatingBar};

const READY: &str = "Talk or type a command.";
/// How long a result stays readable in the panel.
const MESSAGE_FOR: Duration = Duration::from_secs(60);

static BAR: OnceLock<Weak<FloatingBar>> = OnceLock::new();

#[derive(Default)]
struct Notch {
    live: Option<LiveState>,
    message: Option<(String, Instant)>,
    error: bool,
    ticks: u64,
    scale: f32,
    /// "Off" was chosen, but a question needs an answer.
    shown_for_question: bool,
    #[cfg(windows)]
    win: win::Placed,
    timer: slint::Timer,
}

thread_local! {
    static NOTCH: RefCell<Notch> = RefCell::new(Notch::default());
}

/// What the mascot shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Face {
    pub mood: &'static str,
    pub title: &'static str,
    pub detail: String,
}

/// One honest state out of everything that is going on. A question
/// comes first: nothing moves until it is answered.
pub fn face(facts: &NotchFacts, live: Option<LiveState>, message: Option<&str>) -> Face {
    let step = facts.step.trim();
    let step_or = |other: &str| if step.is_empty() { other.to_string() } else { step.to_string() };
    let (mood, title, detail) = if facts.confirm.is_some() {
        ("confirm", "Is this OK?", String::new())
    } else if facts.question.is_some() {
        ("confirm", "One question", String::new())
    } else if facts.paused {
        let why = facts.paused_reason.trim();
        ("paused", "Paused", if why.is_empty() { "Press Resume to go on.".into() } else { why.to_string() })
    } else if facts.running {
        if facts.thinking {
            ("thinking", "Thinking", step_or("Working it out"))
        } else {
            ("working", "Working", step_or("Working on it"))
        }
    } else {
        match live {
            Some(LiveState::Connecting) => ("thinking", "Connecting", "Getting ready to listen.".into()),
            Some(LiveState::Listening) => {
                ("listening", "Listening", message.unwrap_or("Say what you want done.").to_string())
            }
            Some(LiveState::Speaking) => ("listening", "Speaking", message.unwrap_or("Here is the answer.").to_string()),
            Some(LiveState::Thinking) => ("thinking", "Thinking", message.unwrap_or("One moment.").to_string()),
            Some(LiveState::Working) => ("working", "Working", message.unwrap_or("Working on it").to_string()),
            Some(LiveState::Stopped) | None => ("idle", "Ready", message.unwrap_or(READY).to_string()),
        }
    };
    Face { mood, title, detail }
}

/// Run something with the notch window. Only on the window thread.
fn with_bar(f: impl FnOnce(&FloatingBar)) {
    if let Some(bar) = BAR.get().and_then(|weak| weak.upgrade()) {
        f(&bar);
    }
}

/// Install on the first show, before the 40 ms tracking timer starts.
pub fn shown(bar: &FloatingBar) {
    #[cfg(windows)]
    if let Some(hwnd) = win::handle_of(bar.window()) {
        win::remove_frame(hwnd);
        bar.window().request_redraw();
    }
}

/// Start driving this window. Call once, on the window thread.
pub fn attach(bar: &FloatingBar, state: Arc<AppState>) {
    let _ = BAR.set(bar.as_weak());
    bar.on_shape_changed(|| {
        #[cfg(windows)]
        with_bar(|bar| {
            NOTCH.with(|n| {
                if let Ok(mut n) = n.try_borrow_mut() {
                    win::cut(bar, &mut n.win);
                }
            })
        });
    });
    let weak = bar.as_weak();
    NOTCH.with(|n| {
        n.borrow().timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(40),
            move || {
                if let Some(bar) = weak.upgrade() {
                    tick(&bar, &state);
                }
            },
        )
    });
}

fn tick(bar: &FloatingBar, state: &Arc<AppState>) {
    let ticks = NOTCH.with(|n| {
        let mut n = n.borrow_mut();
        n.ticks += 1;
        n.ticks
    });
    if ticks % 5 == 1 {
        update(bar, state);
    }
    if !bar.window().is_visible() {
        return;
    }
    let scale = bar.window().scale_factor();
    NOTCH.with(|n| {
        let mut n = n.borrow_mut();
        if n.scale != scale {
            n.scale = scale;
            if let Some(image) = crate::mascot::for_scale(
                &bar.get_mascot_art(),
                bar.get_mascot_width(),
                bar.get_mascot_height(),
                scale,
            ) {
                bar.set_mascot(image);
            }
        }
    });
    #[cfg(windows)]
    {
        NOTCH.with(|n| win::place(bar, &mut n.borrow_mut().win));
        // Outside the borrow: opening the panel calls back into `cut`.
        // The AI moves the same mouse: while a job runs, only a click
        // opens the panel.
        if let Some(inside) = win::pointer_inside(bar) {
            let inside = inside && (bar.get_open() || !bar.get_running());
            if bar.get_pointer_inside() != inside {
                bar.set_pointer_inside(inside);
            }
        }
    }
}

/// Bring what the notch shows up to date.
fn update(bar: &FloatingBar, state: &Arc<AppState>) {
    let mut facts = state.adapter.notch_facts();
    if facts.confirm.is_none() {
        facts.confirm = state.live_confirm.lock().unwrap().clone();
    }
    let (live, message, error) = NOTCH.with(|n| {
        let mut n = n.borrow_mut();
        if n.message.as_ref().is_some_and(|(_, at)| at.elapsed() > MESSAGE_FOR) {
            n.message = None;
        }
        (n.live, n.message.as_ref().map(|(text, _)| text.clone()), n.error)
    });
    let mut face = face(&facts, live, message.as_deref());
    if error && message.is_some() && face.mood == "idle" {
        face.mood = "error";
        face.title = "Needs attention";
    }
    bar.set_mood(face.mood.into());
    bar.set_state_title(face.title.into());
    bar.set_state_detail(face.detail.into());
    bar.set_running(facts.running);
    bar.set_paused(facts.paused);
    bar.set_live(live.is_some_and(|s| s != LiveState::Stopped));
    let asks = facts.confirm.is_some() || facts.question.is_some();
    bar.set_prompt(facts.confirm.unwrap_or_default().into());
    bar.set_question(facts.question.unwrap_or_default().into());
    #[cfg(windows)]
    {
        bar.set_still(win::animations_off());
        // While the AI looks at the screen it must see what is behind
        // the mascot, not the mascot.
        win::hide_from_pictures(bar, facts.running || bar.get_live());
    }
    // A question is useless where nobody can see it.
    let shown_for_question = NOTCH.with(|n| n.borrow().shown_for_question);
    if asks && !bar.window().is_visible() {
        if crate::float_style() == "Off" {
            NOTCH.with(|n| n.borrow_mut().shown_for_question = true);
            crate::apply_float_style(bar, "Top bar", true);
        } else {
            crate::show_floating(bar);
        }
    } else if !asks && shown_for_question {
        NOTCH.with(|n| n.borrow_mut().shown_for_question = false);
        crate::apply_float_style(bar, crate::float_style(), false);
    }
}

/// Say something in the panel and show it for a few seconds.
/// Safe to call from any thread.
pub fn say(text: impl Into<String>) {
    show_message(text.into(), false);
}

pub fn error(text: &str) {
    show_message(text.to_string(), true);
}

fn show_message(text: String, error: bool) {
    let _ = slint::invoke_from_event_loop(move || {
        NOTCH.with(|n| {
            let mut n = n.borrow_mut();
            n.message = Some((text, Instant::now()));
            n.error = error;
        });
        with_bar(|bar| {
            if crate::float_style() != "Off" {
                if !bar.window().is_visible() {
                    crate::show_floating(bar);
                }
                // During live voice the small form shows it already.
                if error || !bar.get_live() {
                    bar.invoke_peek();
                }
            }
        });
    });
}

/// Keep the last words open for a few seconds after live voice ended.
/// Only on the window thread.
pub fn linger() {
    let any = NOTCH.with(|n| n.borrow().message.is_some());
    if any && crate::float_style() != "Off" {
        with_bar(|bar| {
            bar.set_live(false);
            bar.invoke_peek();
        });
    }
}

/// Live voice changed state. Only on the window thread.
pub fn live(state: LiveState) {
    NOTCH.with(|n| {
        let mut n = n.borrow_mut();
        n.live = (state != LiveState::Stopped).then_some(state);
        // What was said before belongs to the last thing asked.
        if state == LiveState::Connecting {
            n.message = None;
        }
    });
    if state == LiveState::Stopped {
        with_bar(|bar| bar.set_level(0.0));
    }
}

/// The microphone level, 0 to 1. Only on the window thread.
pub fn level(level: f32) {
    with_bar(|bar| bar.set_level(level));
}

/// How far the curved top corner sticks out on one pixel row. Rounded
/// up, so the soft edge of the drawing is never cut.
#[cfg(any(windows, test))]
fn ear_reach(ear: i32, row: i32) -> i32 {
    let (r, up) = (ear as f32, (ear - row) as f32);
    (r - (r * r - up * up).max(0.0).sqrt()).ceil() as i32
}

#[cfg(windows)]
#[allow(unused_imports)]
pub use win::{handle_of, remove_frame};

#[cfg(windows)]
mod win {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use slint::ComponentHandle;
    use windows::Win32::Foundation::{HWND, POINT, RECT};
    use windows::Win32::Graphics::Gdi::{
        CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn, RGN_OR,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindowLongPtrW, GetWindowRect,
        SetForegroundWindow, SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos,
        ShowWindow, SystemParametersInfoW, GWL_EXSTYLE, HWND_TOPMOST, SM_CXSCREEN,
        SPI_GETCLIENTAREAANIMATION, SWP_NOACTIVATE, SWP_NOSIZE, SW_HIDE, SW_SHOWNOACTIVATE,
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WS_EX_APPWINDOW,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };

    use crate::FloatingBar;

    // Winit's undecorated windows still carry WS_CAPTION. Windows can
    // paint a small tool caption over the client area on reactivation.
    // Keep the native frame out of these two overlays even when winit
    // rewrites styles after showing the window or changing DPI.
    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_STYLE, STYLESTRUCT, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOZORDER,
        WM_NCACTIVATE, WM_NCPAINT, WM_NCCALCSIZE, WM_NCDESTROY, WM_STYLECHANGING, WS_CAPTION, WS_EX_WINDOWEDGE, WS_MAXIMIZEBOX,
        WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
    };

    fn overlay_style(index: i32, style: u32) -> u32 {
        if index == GWL_STYLE.0 {
            (style | WS_POPUP.0) & !(WS_CAPTION | WS_THICKFRAME | WS_SYSMENU
                | WS_MINIMIZEBOX | WS_MAXIMIZEBOX).0
        } else if index == GWL_EXSTYLE.0 {
            (style | WS_EX_TOOLWINDOW.0) & !(WS_EX_APPWINDOW | WS_EX_WINDOWEDGE).0
        } else {
            style
        }
    }

    unsafe extern "system" fn frame_filter(
        window: HWND, msg: u32, wp: WPARAM, lp: LPARAM, id: usize, _: usize,
    ) -> LRESULT {
        // A tool window can receive non-client paints even when its style
        // is already correct. This surface is entirely custom-drawn.
        match msg {
            WM_NCPAINT | WM_NCCALCSIZE => return LRESULT(0),
            WM_NCACTIVATE => return LRESULT(1),
            _ => {}
        }
        if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(window, Some(frame_filter), id);
        }
        let result = DefSubclassProc(window, msg, wp, lp);
        if msg == WM_STYLECHANGING && lp.0 != 0 {
            // Windows supplies this writable structure only during this message.
            let change = &mut *(lp.0 as *mut STYLESTRUCT);
            change.styleNew = overlay_style(wp.0 as i32, change.styleNew);
        }
        result
    }

    pub fn remove_frame(window: HWND) {
        // Only called by the owning UI thread. Reinstalling with the
        // same ID updates the existing subclass instead of stacking it.
        unsafe {
            let _ = SetWindowSubclass(window, Some(frame_filter), 1, 0);
            use windows::Win32::Graphics::Dwm::{
                DwmSetWindowAttribute, DWMWA_NCRENDERING_POLICY, DWMNCRP_DISABLED,
            };
            let policy = DWMNCRP_DISABLED;
            let _ = DwmSetWindowAttribute(window, DWMWA_NCRENDERING_POLICY,
                &policy as *const _ as *const std::ffi::c_void, std::mem::size_of_val(&policy) as u32);
            let mut changed = false;
            for index in [GWL_STYLE, GWL_EXSTYLE] {
                let old = GetWindowLongPtrW(window, index) as u32;
                let new = overlay_style(index.0, old);
                if old != new {
                    SetWindowLongPtrW(window, index, new as isize);
                    changed = true;
                }
            }
            if changed {
                let _ = SetWindowPos(window, None, 0, 0, 0, 0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED);
            }
        }
    }

    #[test]
    fn native_caption_cannot_return_after_activation() {
        // Observed on the 560 x 360 floating window on Windows.
        let stripped = overlay_style(GWL_STYLE.0, 0x16ca0000);
        assert_eq!(stripped, 0x96000000);
        assert_eq!(overlay_style(GWL_STYLE.0, stripped | WS_CAPTION.0), stripped);
        assert_eq!(overlay_style(GWL_EXSTYLE.0, 0x080801b8), 0x080800b8);
    }

    /// What was last done to the window, so it is only done once.
    #[derive(Default)]
    pub struct Placed {
        window: isize,
        shape: Option<(i32, i32, i32, i32)>,
        excluded: bool,
        /// The app the user was in before the notch appeared.
        before: isize,
    }

    fn handle(bar: &FloatingBar) -> Option<HWND> {
        handle_of(bar.window())
    }

    pub fn handle_of(window: &slint::Window) -> Option<HWND> {
        let handle = window.window_handle();
        match handle.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut _)),
            _ => None,
        }
    }

    fn rect(window: HWND) -> Option<RECT> {
        let mut r = RECT::default();
        // SAFETY: `r` outlives the call.
        unsafe { GetWindowRect(window, &mut r) }.ok()?;
        Some(r)
    }

    /// Remember where the user was working, so the notch does not take
    /// the keyboard away when it appears.
    pub fn about_to_show(placed: &mut Placed) {
        // SAFETY: no arguments.
        placed.before = unsafe { GetForegroundWindow() }.0 as isize;
        // A hidden window may return with a recycled HWND. Reapply
        // the frame filter and rebuild the hit region on every show.
        placed.window = 0;
        placed.shape = None;
    }

    /// Keep the window top-centre on the main screen, above other
    /// windows and off the taskbar. Runs all the time, so a new screen
    /// size or a plugged-in screen is followed by itself.
    pub fn place(bar: &FloatingBar, placed: &mut Placed) {
        let Some(window) = handle(bar) else { return };
        if placed.window != window.0 as isize {
            let before = HWND(placed.before as *mut _);
            *placed = Placed { window: window.0 as isize, ..Placed::default() };
            // SAFETY: a live window of this thread; all calls only
            // change how it is shown.
            unsafe {
                let _ = ShowWindow(window, SW_HIDE);
                remove_frame(window);
                cut(bar, placed);
                let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
                if GetForegroundWindow() == window && !before.0.is_null() && before != window
                    && GetWindowLongPtrW(before, GWL_EXSTYLE) & WS_EX_NOACTIVATE.0 as isize == 0
                {
                    let _ = SetForegroundWindow(before);
                }
            }
        }
        // The window toolkit writes its own style back now and then. The
        // notch then counts as an app: it gets a taskbar button, and
        // "the window in front" could mean the notch.
        // SAFETY: a live window of this thread.
        unsafe {
            let current = GetWindowLongPtrW(window, GWL_STYLE) as u32;
            if current != overlay_style(GWL_STYLE.0, current) {
                placed.shape = None;
                remove_frame(window);
                bar.window().request_redraw();
            }
            let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
            let wanted = (style | WS_EX_TOOLWINDOW.0 as isize) & !(WS_EX_APPWINDOW.0 as isize);
            if style != wanted {
                SetWindowLongPtrW(window, GWL_EXSTYLE, wanted);
            }
        }
        if bar.get_notch() {
            if let Some(r) = rect(window) {
                // SAFETY: plain values; the window belongs to us.
                unsafe {
                    let left = (GetSystemMetrics(SM_CXSCREEN) - (r.right - r.left)) / 2;
                    if r.left != left || r.top != 0 {
                        let _ = SetWindowPos(
                            window,
                            Some(HWND_TOPMOST),
                            left,
                            0,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                    }
                }
            }
        }
        cut(bar, placed);
    }

    /// Cut the window to the black shape. Outside it there is no
    /// window at all, so clicks go to the app below.
    pub fn cut(bar: &FloatingBar, placed: &mut Placed) {
        let Some(window) = handle(bar) else { return };
        if !bar.get_notch() && !bar.get_mini() {
            if placed.shape.take().is_some() {
                // SAFETY: removes the region.
                unsafe { SetWindowRgn(window, None, true) };
            }
            return;
        }
        let Some(r) = rect(window) else { return };
        let scale = bar.window().scale_factor();
        let real = |v: f32| (v * scale).ceil() as i32;
        // Growing: make room first. Shrinking: follow the picture.
        let w = real(bar.get_shape_width().max(bar.get_target_width()));
        let h = real(bar.get_shape_height().max(bar.get_target_height()));
        let ear = real(bar.get_ear());
        let left = (r.right - r.left - w) / 2;
        let signature = (left, w, h, ear);
        if placed.shape == Some(signature) {
            return;
        }
        // A little less round than the drawing, whose soft edge would
        // be cut off otherwise.
        let round = real(20.0);
        // SAFETY: the regions are made here; the window owns `body`
        // after SetWindowRgn, each `line` is deleted.
        unsafe {
            let body = CreateRoundRectRgn(left, if bar.get_mini() { 0 } else { -round }, left + w + 1, h + 1, round * 2, round * 2);
            for row in 0..ear {
                let reach = super::ear_reach(ear, row);
                let line = CreateRectRgn(left - reach, row, left + w + reach, row + 1);
                CombineRgn(Some(body), Some(body), Some(line), RGN_OR);
                let _ = DeleteObject(line.into());
            }
            if SetWindowRgn(window, Some(body), true) != 0 {
                placed.shape = Some(signature);
                // Force the newly exposed client pixels to paint after the
                // region changes, including the very last collapse frame.
                bar.window().request_redraw();
            } else {
                // Windows takes ownership only on success. Retry next tick.
                let _ = DeleteObject(body.into());
            }
        }
    }

    /// Is the mouse on the black shape? None when that is unknown.
    pub fn pointer_inside(bar: &FloatingBar) -> Option<bool> {
        let r = rect(handle(bar)?)?;
        let mut p = POINT::default();
        // SAFETY: `p` outlives the call.
        unsafe { GetCursorPos(&mut p) }.ok()?;
        let scale = bar.window().scale_factor();
        let (w, h) = (bar.get_shape_width() * scale, bar.get_shape_height() * scale);
        let middle = (r.left + r.right) as f32 / 2.0;
        Some((p.x as f32 - middle).abs() <= w / 2.0 && p.y >= r.top && (p.y - r.top) as f32 <= h)
    }

    pub fn hide_from_pictures(bar: &FloatingBar, hide: bool) {
        let Some(window) = handle(bar) else { return };
        super::NOTCH.with(|n| {
            let placed = &mut n.borrow_mut().win;
            if placed.window == window.0 as isize && placed.excluded != hide {
                let how = if hide { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
                // SAFETY: a live window of this process.
                if unsafe { SetWindowDisplayAffinity(window, how) }.is_ok() {
                    placed.excluded = hide;
                }
            }
        });
    }

    /// Windows Settings > Accessibility > Visual effects > Animation.
    pub fn animations_off() -> bool {
        let mut on = windows::core::BOOL(1);
        // SAFETY: the setting is one BOOL, written into `on`.
        let read = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some(&mut on as *mut _ as *mut _),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
        read.is_ok() && !on.as_bool()
    }
}

/// Call right before the window is shown.
pub fn about_to_show() {
    #[cfg(windows)]
    NOTCH.with(|n| {
        if let Ok(mut n) = n.try_borrow_mut() {
            win::about_to_show(&mut n.win);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_comes_before_everything_else() {
        let facts = NotchFacts {
            confirm: Some("Shut down this PC?".into()),
            running: true,
            paused: true,
            ..NotchFacts::default()
        };
        let shown = face(&facts, Some(LiveState::Listening), None);
        assert_eq!((shown.mood, shown.title), ("confirm", "Is this OK?"));
    }

    #[test]
    fn a_job_shows_its_own_step_while_listening() {
        let facts = NotchFacts {
            running: true,
            step: "Step 2 of 30 · Opening Downloads".into(),
            ..NotchFacts::default()
        };
        let shown = face(&facts, Some(LiveState::Listening), None);
        assert_eq!(shown.mood, "working");
        assert_eq!(shown.detail, "Step 2 of 30 · Opening Downloads");
        let thinking = NotchFacts { thinking: true, ..facts };
        assert_eq!(face(&thinking, None, None).mood, "thinking");
    }

    #[test]
    fn the_top_corners_are_cut_along_the_curve() {
        for ear in [12, 15, 18] {
            assert_eq!(ear_reach(ear, 0), ear);
            assert_eq!(ear_reach(ear, ear), 0);
            assert!((1..=ear).all(|row| ear_reach(ear, row) <= ear_reach(ear, row - 1)));
        }
        assert_eq!(ear_reach(12, 6), 2);
    }

    #[test]
    fn at_rest_it_shows_the_last_result_then_the_hint() {
        let facts = NotchFacts::default();
        assert_eq!(face(&facts, None, Some("Opened Chrome.")).detail, "Opened Chrome.");
        let ready = face(&facts, None, None);
        assert_eq!((ready.mood, ready.title, ready.detail.as_str()), ("idle", "Ready", READY));
    }
}
