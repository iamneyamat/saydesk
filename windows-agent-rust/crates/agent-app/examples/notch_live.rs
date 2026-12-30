// Shows the real notch window on this PC for a few seconds and checks
// it: place, shape, click-through, no jump, pictures without it.
// Clicks nothing and types nothing. Pictures hold only the top middle
// of the screen. Usage: notch_live <outdir>
#![cfg(windows)]
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use slint::ComponentHandle;
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetSystemMetrics, GetWindowRect, GetWindowThreadProcessId,
    FindWindowW, GetClassNameW, GetWindowLongPtrW, IsWindowVisible, WindowFromPoint,
    GWL_EXSTYLE, GWL_STYLE, SM_CXSCREEN,
};

slint::include_modules!();

#[allow(dead_code)]
#[path = "../src/adapter.rs"]
mod adapter;
#[allow(dead_code)]
#[path = "../src/notch.rs"]
mod notch;
#[allow(dead_code)]
#[path = "../src/pointer.rs"]
mod pointer;
#[allow(dead_code)]
#[path = "../src/marks.rs"]
mod marks;
mod language {
    pub fn teach(_: &crate::Words<'_>) {}
}
mod live {
    pub mod audio {
        pub fn muted() -> bool {
            std::env::args().any(|a| a == "--muted")
        }
    }
    #[allow(dead_code)]
    #[path = "../../src/live/state.rs"]
    mod state;
    pub use state::LiveState;
}

// Nothing is read from or written to the settings of the real app.
mod prefs {
    pub fn load(_: &str) -> Option<String> { None }
    pub fn save(_: &str, _: &str) {}
}

mod providers {
    pub fn open_url(_: &str) -> Result<(), String> {
        Ok(())
    }
}

struct Script(Mutex<adapter::NotchFacts>);
impl Script {
    fn notch_facts(&self) -> adapter::NotchFacts {
        self.0.lock().unwrap().clone()
    }
}
pub struct AppState {
    adapter: Script,
    live_confirm: Mutex<Option<String>>,
}
fn float_style() -> &'static str {
    "Notch pill"
}
fn show_floating(bar: &FloatingBar) {
    notch::about_to_show();
    if bar.show().is_ok() { notch::shown(bar); }
}
fn apply_float_style(bar: &FloatingBar, _style: &str, _show: bool) {
    show_floating(bar);
}

fn ours(x: i32, y: i32) -> bool {
    let mut owner = 0u32;
    unsafe { GetWindowThreadProcessId(WindowFromPoint(POINT { x, y }), Some(&mut owner)) };
    owner == std::process::id()
}

fn picture(path: String, left: i32, width: i32, height: i32) {
    let image = agent_core::win_screen::grab((left as i64, 0, width as i64, height as i64)).unwrap();
    let mut out = format!("P6\n{} {}\n255\n", image.width(), image.height()).into_bytes();
    out.extend_from_slice(image.as_raw());
    std::fs::write(path, out).unwrap();
}

/// Our own window as Windows has it, even behind the lock screen.
fn own_picture(path: String, window: isize) {
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
    let window = windows::Win32::Foundation::HWND(window as *mut _);
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(window, &mut r);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let map = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
        let old = SelectObject(dc, map.into());
        let done = PrintWindow(window, dc, PRINT_WINDOW_FLAGS(2)).as_bool();
        let px = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize);
        let mut out = Vec::with_capacity((w * h * 3) as usize);
        let mut clear = 0;
        for p in px.chunks(4) {
            let rest = 255 - p[3] as u16;
            clear += (p[3] == 0) as usize;
            for (c, desk) in [(p[2], 196u16), (p[1], 204), (p[0], 216)] {
                out.push((c as u16 + desk * rest / 255).min(255) as u8);
            }
        }
        println!("own picture {done}, see-through pixels {} %", clear * 100 / (w * h) as usize);
        image::save_buffer(std::path::Path::new(&path).with_extension("png"),
            &out, w as u32, h as u32, image::ColorType::Rgb8).unwrap();
        SelectObject(dc, old);
        let _ = DeleteObject(map.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
    }
}

fn main() {
    let out = std::env::args().nth(1).expect("outdir");
    let before = unsafe { GetForegroundWindow() }.0 as isize;
    let state = Arc::new(AppState {
        adapter: Script(Mutex::new(Default::default())),
        live_confirm: Mutex::new(None),
    });
    let overlay = AnnotationOverlay::new().unwrap();
    pointer::attach(&overlay);
    let captions = AnnotationOverlay::new().unwrap();
    pointer::attach_caption(&captions);
    marks::attach();
    let bar = FloatingBar::new().unwrap();
    show_floating(&bar);
    notch::attach(&bar, state.clone());
    let weak = bar.as_weak();
    let caption_weak = captions.as_weak();
    let scale = bar.window().scale_factor();
    let mid = unsafe { GetSystemMetrics(SM_CXSCREEN) } / 2;
    let px = move |v: f32| (v * scale) as i32;
    let left = mid - px(300.0);
    std::thread::spawn(move || {
        let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
        let set = |facts: adapter::NotchFacts| *state.adapter.0.lock().unwrap() = facts;
        let check = |what: &str, ok: bool| println!("{} {what}", if ok { "ok  " } else { "FAIL" });
        wait(1200);
        println!("scale {scale}, middle of the main screen {mid}");
        // Isolate this check from any existing SayDesk process. PrintWindow
        // captures only our test windows, never the user's desktop.
        if std::env::var_os("SAYDESK_CYCLE_TEST").is_some() {
            use windows::Win32::UI::WindowsAndMessaging::{
                SetWindowLongPtrW, WS_CAPTION, WS_THICKFRAME, WS_POPUP,
            };
            let (tx, rx) = std::sync::mpsc::channel();
            let focused = std::env::var("SAYDESK_CYCLE_TEST").as_deref() == Ok("focus");
            for i in (if focused { 7 } else { 0 })..12 {
                let (bar, opened) = (weak.clone(), tx.clone());
                slint::invoke_from_event_loop(move || {
                    let bar = bar.upgrade().unwrap();
                    if i % 3 == 1 {
                        bar.hide().unwrap();
                        show_floating(&bar);
                    }
                    bar.invoke_peek();
                    opened.send(()).unwrap();
                }).unwrap();
                rx.recv_timeout(Duration::from_secs(3)).unwrap();
                wait(if i % 2 == 0 { 420 } else { 90 });
                let bar = weak.clone();
                let collapsed = tx.clone();
                slint::invoke_from_event_loop(move || {
                    let bar = bar.upgrade().unwrap();
                    let hwnd = notch::handle_of(bar.window()).unwrap();
                    // Simulate the toolkit restoring its original frame.
                    unsafe {
                        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
                        SetWindowLongPtrW(hwnd, GWL_STYLE, style | WS_CAPTION.0 as isize);
                        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_NCACTIVATE, WM_NCPAINT};
                        use windows::Win32::Foundation::{WPARAM, LPARAM};
                        for active in [0, 1] {
                            assert_eq!(SendMessageW(hwnd, WM_NCACTIVATE, Some(WPARAM(active)), Some(LPARAM(0))).0, 1);
                            SendMessageW(hwnd, WM_NCPAINT, Some(WPARAM(1)), None);
                        }
                    }
                    bar.invoke_collapse();
                    collapsed.send(()).unwrap();
                }).unwrap();
                rx.recv_timeout(Duration::from_secs(3)).unwrap();
                wait(480);
                let (out, bar, tx) = (out.clone(), weak.clone(), tx.clone());
                slint::invoke_from_event_loop(move || {
                    let bar = bar.upgrade().unwrap();
                    let hwnd = notch::handle_of(bar.window()).unwrap();
                    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
                    assert_eq!(style & (WS_CAPTION | WS_THICKFRAME).0, 0);
                    assert_ne!(style & WS_POPUP.0, 0);
                    assert!(!bar.get_open());
                    assert!((bar.get_shape_width() - 124.0).abs() < 1.0);
                    assert!((bar.get_shape_height() - 66.0).abs() < 1.0);
                    println!("cycle {} closed frame {style:x}", i + 1);
                    if i % 3 == 1 {
                        own_picture(format!("{out}/reactivated-{i}.ppm"), hwnd.0 as isize);
                    }
                    if i == 11 {
                        own_picture(format!("{out}/reopened.ppm"), hwnd.0 as isize);
                        pointer::caption("নিচের Save বাটনে ক্লিক করুন। Your changes are ready.");
                        bar.invoke_peek();
                    }
                    tx.send(()).unwrap();
                }).unwrap();
                rx.recv_timeout(Duration::from_secs(3)).unwrap();
            }
            wait(600);
            slint::invoke_from_event_loop(move || {
                let view = caption_weak.upgrade().unwrap();
                let hwnd = notch::handle_of(view.window()).unwrap();
                assert_eq!(unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32 & WS_CAPTION.0, 0);
                assert_eq!(unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } & 0x080000a0, 0x080000a0);
                own_picture(format!("{out}/captions.ppm"), hwnd.0 as isize);
                let bar = weak.upgrade().unwrap();
                own_picture(format!("{out}/composer.ppm"), notch::handle_of(bar.window()).unwrap().0 as isize);
                pointer::clear();
                if focused { println!("PASS 5 activation and repaint cycles"); }
                else { println!("PASS 12 cycles"); }
                slint::quit_event_loop().unwrap();
            }).unwrap();
            return;
        }
        let window = unsafe { FindWindowW(None, windows::core::w!("SayDesk")) }.unwrap_or_default();
        unsafe {
            let front = GetForegroundWindow();
            let mut name = [0u16; 80];
            let n = GetClassNameW(front, &mut name);
            println!("front {:?} {}", front, String::from_utf16_lossy(&name[..n as usize]));
            for (what, w) in [("before", windows::Win32::Foundation::HWND(before as *mut _)), ("front", front)] {
                let mut owner = 0u32;
                GetWindowThreadProcessId(w, Some(&mut owner));
                let mut title = [0u16; 60];
                let n = windows::Win32::UI::WindowsAndMessaging::GetWindowTextW(w, &mut title);
                println!("front check {what} {w:?} ours {} title {:?} ex {:x}", owner == std::process::id(), String::from_utf16_lossy(&title[..n as usize]).chars().take(16).collect::<String>(), GetWindowLongPtrW(w, GWL_EXSTYLE));
            }
            let region = windows::Win32::Graphics::Gdi::CreateRectRgn(0, 0, 0, 0);
            let kind = windows::Win32::Graphics::Gdi::GetWindowRgn(window, region);
            let mut b = RECT::default();
            windows::Win32::Graphics::Gdi::GetRgnBox(region, &mut b);
            println!("ours {window:?} visible {} style {:x} ex {:x} region {kind:?} {b:?}", IsWindowVisible(window).as_bool(), GetWindowLongPtrW(window, GWL_STYLE), GetWindowLongPtrW(window, GWL_EXSTYLE));
        }
        let frame = || {
            let mut r = RECT::default();
            let _ = unsafe { GetWindowRect(window, &mut r) };
            (r.left, r.top, r.right, r.bottom)
        };
        let first = frame();
        println!("window {first:?}");
        let own = window.0 as isize;
        own_picture(format!("{out}/own-rest.ppm"), own);
        println!("a full-screen app is there: {}", notch::full_screen_app());
        // At rest it is a line of 7 on the top edge.
        check("the notch takes clicks", ours(mid, px(3.0)));
        check("flush with the top, centred", first.1 == 0 && (first.0 + first.2 - mid * 2).abs() <= 1);
        check("beside it, clicks go to the app below", !ours(mid - px(90.0), px(30.0)) && !ours(mid + px(90.0), px(30.0)));
        check("below it, clicks go to the app below", !ours(mid, px(80.0)) && !ours(mid, px(200.0)));
        check("the keyboard stays with the app in front", unsafe { GetForegroundWindow() }.0 as isize == before);
        picture(format!("{out}/live-rest.ppm"), left, px(600.0), px(240.0));

        set(adapter::NotchFacts { running: true, step: "Opening Downloads".into(), ..Default::default() });
        wait(700);
        picture(format!("{out}/live-working-hidden.ppm"), left, px(600.0), px(240.0));
        set(Default::default());
        wait(500);

        set(adapter::NotchFacts { confirm: Some("Shut down this PC now? Open work may be lost.".into()), ..Default::default() });
        let start = Instant::now();
        let mut moved = 0;
        while start.elapsed() < Duration::from_millis(900) {
            if frame() != first { moved += 1; }
            wait(8);
        }
        check("the window does not move while it opens", moved == 0);
        check("the open panel takes clicks", ours(mid - px(200.0), px(60.0)));
        check("below the panel, clicks go to the app below", !ours(mid, px(300.0)));
        picture(format!("{out}/live-confirm.ppm"), left, px(600.0), px(240.0));
        own_picture(format!("{out}/own-confirm.ppm"), own);
        set(Default::default());
        wait(900);
        check("closed again", !ours(mid - px(200.0), px(40.0)) && ours(mid, px(3.0)));
        picture(format!("{out}/live-closed.ppm"), left, px(600.0), px(240.0));

        // These windows keep themselves out of pictures. For this check
        // they may be in them, from before they are shown: changing it
        // later needs a repaint, and that would hide a missing one.
        for title in [windows::core::w!("SayDesk marker"), windows::core::w!("SayDesk drawing"), windows::core::w!("SayDesk drawing tools"), windows::core::w!("SayDesk captions")] {
            use windows::Win32::UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_NONE};
            unsafe {
                if let Ok(w) = FindWindowW(None, title) { let _ = SetWindowDisplayAffinity(w, WDA_NONE); }
            }
        }

        // The click marker: far away at rest, over the place when asked,
        // never in the way.
        let marker = unsafe { FindWindowW(None, windows::core::w!("SayDesk marker")) }.unwrap_or_default();
        let place = || {
            let mut r = RECT::default();
            let _ = unsafe { GetWindowRect(marker, &mut r) };
            (r.left, r.top, r.right, r.bottom)
        };
        let front = || unsafe { GetForegroundWindow() }.0 as isize;
        check("the marker waits outside the screen", place().0 < -20_000);
        let quiet = || unsafe { GetWindowLongPtrW(marker, GWL_EXSTYLE) } & 0x0800_0080 == 0x0800_0080
            && unsafe { GetWindowLongPtrW(marker, GWL_EXSTYLE) } & 0x4_0000 == 0;
        check("the marker has no taskbar button and never takes the keyboard", quiet());
        let at = (mid + px(200.0), px(400.0));
        for (label, acting) in [("Dhaka street food tour", true), ("Second place", false)] {
            let before = front();
            let asked = Instant::now();
            let _ = slint::invoke_from_event_loop(move || {
                pointer::mark((at.0 as i64, at.1 as i64), label, acting);
            });
            while place().0 < -20_000 && asked.elapsed() < Duration::from_secs(1) { wait(2); }
            println!("marker there after {:?}: {:?}", asked.elapsed(), place());
            wait(350);
            let r = place();
            check("the marker is around the place", r.0 < at.0 && at.0 < r.2 && r.1 < at.1 && at.1 < r.3);
            check("clicks go through the marker", !ours(at.0, at.1) && !ours(at.0 + px(40.0), at.1 + px(20.0)));
            check("the keyboard stays where it was", front() == before);
            let shown = agent_core::win_screen::grab((at.0 as i64 - 60, at.1 as i64 - 60, 120, 120)).unwrap();
            let petrol = shown.pixels().filter(|p| p[1] > p[0].saturating_add(60) && p[2] > p[0].saturating_add(60)).count();
            check("the marker can be seen", petrol > 30);
            wait(if acting { 1200 } else { 100 });
            if acting { check("the marker stays between two steps", place() == r); }
        }
        wait(6200);
        check("the marker is away again", place().0 < -20_000);
        check("the marker still has no taskbar button", quiet());
        // What the AI draws to explain something, over the real screen.
        {
            use agent_core::marks::{Placed, Shape};
            let find = |title| unsafe { FindWindowW(None, title) }.unwrap_or_default();
            let sheet = find(windows::core::w!("SayDesk drawing"));
            let chip = find(windows::core::w!("SayDesk drawing tools"));
            let size = |w| {
                let mut r = RECT::default();
                let _ = unsafe { GetWindowRect(w, &mut r) };
                r
            };
            check("the drawing waits outside the screen", size(sheet).left < -20_000 && size(chip).left < -20_000);
            let screen = agent_core::win_screen::monitors()[0].rect;
            let before = front();
            let asked = Instant::now();
            let _ = slint::invoke_from_event_loop(move || {
                let mark = |shape, rect, arrow, text: &str| Placed { shape, rect, arrow, text: text.into(), ..Default::default() };
                marks::show(&[
                    mark(Shape::Box, (300, 300, 360, 90), None, "১. প্রথমে এখানে লেখো"),
                    mark(Shape::Circle, (1200, 260, 120, 120), None, "2. Then press this"),
                    mark(Shape::Arrow, (0, 0, 0, 0), Some(((900, 760), (1240, 420))), "এরপর এদিকে যাও"),
                ], screen);
            });
            while size(sheet).left < -20_000 && asked.elapsed() < Duration::from_secs(2) { wait(2); }
            println!("drawing there after {:?}", asked.elapsed());
            wait(500);
            check("clicks go through the drawing", !ours(480, 345) && !ours(1260, 320));
            let c = size(chip);
            check("the button that clears it takes clicks", ours((c.left + c.right) / 2, (c.top + c.bottom) / 2));
            check("the keyboard stays where it was", front() == before);
            // Is it really painted? The edge of the box is petrol and white.
            let painted = || {
                let p = agent_core::win_screen::grab((296, 296, 40, 40)).unwrap();
                p.pixels().filter(|p| p[1] > p[0].saturating_add(60) && p[2] > p[0].saturating_add(60)).count()
            };
            let mut seen = None;
            while seen.is_none() && asked.elapsed() < Duration::from_secs(3) {
                if painted() > 20 { seen = Some(asked.elapsed()); }
                wait(30);
            }
            println!("drawing painted after {seen:?}, window still there {}", size(sheet).left > -20_000);
            check("the drawing can be seen", seen.is_some());
            let b = size(chip);
            let button = agent_core::win_screen::grab((b.left as i64, b.top as i64, (b.right - b.left) as i64, (b.bottom - b.top) as i64)).unwrap();
            // White letters on its dark ground.
            check("the button can be seen", button.pixels().filter(|p| p[0] > 220 && p[1] > 220 && p[2] > 220).count() > 60
                && button.pixels().filter(|p| (p[0], p[1], p[2]) == (0x0b, 0x0d, 0x12)).count() > 1500);
            let (a, b) = (size(sheet), size(chip));
            println!("drawing window {a:?}, its button {b:?}");
            // Only the button: the rest of the screen is the owner's.
            agent_core::win_screen::grab((b.left as i64, b.top as i64, (b.right - b.left) as i64, (b.bottom - b.top) as i64)).unwrap().save(format!("{out}/live-chip.png")).unwrap();
            agent_core::win_screen::grab((280, 280, 400, 170)).unwrap().save(format!("{out}/live-box.png")).unwrap();
            let _ = slint::invoke_from_event_loop(marks::clear);
            wait(300);
            check("the drawing is away again", size(sheet).left < -20_000 && size(chip).left < -20_000);
        }
        // The words of an answer, and the "Paused" banner.
        for (what, title) in [("the caption", windows::core::w!("SayDesk captions")), ("the pause banner", windows::core::w!("SayDesk marker"))] {
            let _ = slint::invoke_from_event_loop(move || {
                if what == "the caption" {
                    pointer::caption("নিচের Save বাটনে click করুন। Your changes are ready.");
                } else {
                    pointer::paused("You moved the mouse.");
                }
            });
            wait(500);
            let mut r = RECT::default();
            let _ = unsafe { GetWindowRect(FindWindowW(None, title).unwrap_or_default(), &mut r) };
            let shown = agent_core::win_screen::grab((r.left as i64, r.top as i64, (r.right - r.left) as i64, (r.bottom - r.top) as i64)).unwrap();
            shown.save(format!("{out}/live-{}.png", what.rsplit(' ').next().unwrap())).unwrap();
            println!("{what} at {r:?}");
            check(&format!("{what} is on the screen"), r.left >= 0);
            let _ = slint::invoke_from_event_loop(|| { pointer::clear(); pointer::resumed(); });
            wait(300);
        }
        // What it costs to just be there.
        let used = || {
            use windows::Win32::Foundation::FILETIME;
            let (mut a, mut b, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
            unsafe {
                let me = windows::Win32::System::Threading::GetCurrentProcess();
                let _ = windows::Win32::System::Threading::GetProcessTimes(me, &mut a, &mut b, &mut k, &mut u);
            }
            let n = |t: FILETIME| ((t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64) as f64 / 1e7;
            n(k) + n(u)
        };
        let began = used();
        wait(6000);
        println!("CPU at rest: {:.2} % of one core", (used() - began) / 6.0 * 100.0);
        let _ = slint::invoke_from_event_loop(|| { let _ = slint::quit_event_loop(); });
    });
    slint::run_event_loop_until_quit().unwrap();
}
