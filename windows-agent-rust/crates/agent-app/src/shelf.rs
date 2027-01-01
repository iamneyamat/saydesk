//! The pages "Apps" and "Files": every app of this PC with a button to
//! connect it, and what went to and from the phone.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use agent_core::files::{size_in_words, MoveState, Moved};
use agent_core::my_apps::{self, PcApp, Way};
use slint::{ComponentHandle, Image, Weak};

use crate::{fresh, load_pref, notch, notice, providers, save_pref, ui, AppItem, AppState, AppWindow, Desk, FileItem};

pub const FILES_PAGE: i32 = 6;

#[derive(Default)]
struct Shelf {
    /// Every app of the Start menu, once it was asked for.
    installed: Vec<PcApp>,
    icons: HashMap<String, Image>,
    search: String,
    looking: bool,
    /// The list of files as it was shown last.
    change: u64,
    /// Files of the phone that came before this are not new.
    seen: i64,
    timer: slint::Timer,
}

thread_local! {
    // Only the window's own thread comes here.
    static SHELF: RefCell<Shelf> = RefCell::default();
}

pub fn bind(app: &AppWindow, state: &Arc<AppState>) {
    bind_apps(app);
    bind_files(app, state);
}

// ----- apps -----

fn bind_apps(app: &AppWindow) {
    let desk = app.global::<Desk>();
    show_apps(app);
    let w = app.as_weak();
    desk.on_apps_wanted(move || {
        let Some(app) = w.upgrade() else { return };
        let look = SHELF.with_borrow_mut(|s| !std::mem::replace(&mut s.looking, true));
        show_apps(&app);
        if look {
            look_for_apps(w.clone());
        }
    });
    let w = app.as_weak();
    desk.on_apps_search(move |text| {
        SHELF.with_borrow_mut(|s| s.search = text.trim().to_lowercase());
        if let Some(app) = w.upgrade() {
            show_apps(&app);
        }
    });
    let w = app.as_weak();
    desk.on_app_connect(move |name, on| {
        let Some(app) = w.upgrade() else { return };
        let one = find(&name).unwrap_or(PcApp { name: name.to_string(), id: String::new() });
        app.set_notice(match my_apps::connect(&one, on) {
            Ok(()) if on => format!("{name} is connected. Say what to do in it.").into(),
            Ok(()) => format!("{name} is disconnected.").into(),
            Err(why) => why.into(),
        });
        show_apps(&app);
    });
    let w = app.as_weak();
    desk.on_app_open(move |name| {
        let id = find(&name).map(|a| a.id).filter(|id| !id.is_empty());
        let opened = id.is_some_and(|id| explorer(format!("\"shell:AppsFolder\\{id}\"")));
        if !opened {
            notice(&w, format!("{name} could not be opened from here. Say \"open {name}\" instead."));
        }
    });
}

fn find(name: &str) -> Option<PcApp> {
    SHELF.with_borrow(|s| s.installed.iter().find(|a| a.name == name).cloned())
        .or_else(|| my_apps::connected().into_iter().find(|a| a.name == name))
}

/// The Start menu takes a second, the icons a few more.
fn look_for_apps(w: Weak<AppWindow>) {
    std::thread::spawn(move || {
        let found = my_apps::installed();
        let apps = found.clone();
        ui(&w, move |app| {
            SHELF.with_borrow_mut(|s| s.installed = found);
            show_apps(app);
        });
        let mut ready: Vec<(String, Pixels)> = Vec::new();
        for (i, app) in apps.iter().enumerate() {
            ready.extend(icon_of(&app.id).map(|p| (app.name.clone(), p)));
            // In a few steps: each one draws the list again.
            if i + 1 == apps.len() || ready.len() == 40 {
                let some = std::mem::take(&mut ready);
                ui(&w, move |app| {
                    SHELF.with_borrow_mut(|s| s.icons.extend(some.into_iter().map(|(name, p)| (name, p.image()))));
                    show_apps(app);
                });
            }
        }
        // Looked up again when the page is opened again.
        ui(&w, |_| SHELF.with_borrow_mut(|s| s.looking = false));
    });
}

fn show_apps(app: &AppWindow) {
    let connected = my_apps::connected();
    let desk = app.global::<Desk>();
    SHELF.with_borrow(|s| {
        let wanted = |a: &&PcApp| s.search.split_whitespace().all(|word| a.name.to_lowercase().contains(word));
        let item = |a: &PcApp, connected: bool| AppItem {
            name: a.name.as_str().into(),
            way: match my_apps::way_of(&a.name) {
                Way::Inside => "inside",
                Way::Scripts => "scripts",
                Way::Screen => "screen",
            }.into(),
            connected,
            icon: s.icons.get(&a.name).cloned().unwrap_or_default(),
            has_icon: s.icons.contains_key(&a.name),
        };
        let mine: Vec<AppItem> = connected.iter().filter(wanted).map(|a| item(a, true)).collect();
        let others = s.installed.iter().filter(wanted)
            .filter(|a| !connected.iter().any(|c| c.name.eq_ignore_ascii_case(&a.name)))
            .map(|a| item(a, false)).collect();
        if let Some(rows) = fresh(desk.get_my_apps(), mine) {
            desk.set_my_apps(rows);
        }
        if let Some(rows) = fresh(desk.get_apps(), others) {
            desk.set_apps(rows);
        }
        desk.set_apps_loading(s.looking && s.installed.is_empty());
    });
}

/// A picture on its way to the window's thread: 4 bytes for each dot.
struct Pixels {
    side: u32,
    rgba: Vec<u8>,
}

impl Pixels {
    fn image(self) -> Image {
        Image::from_rgba8_premultiplied(slint::SharedPixelBuffer::clone_from_slice(&self.rgba, self.side, self.side))
    }
}

/// The picture of an app in the Start menu.
#[cfg(windows)]
fn icon_of(id: &str) -> Option<Pixels> {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::{
        DeleteObject, GetDC, GetDIBits, ReleaseDC, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY};
    const SIDE: i32 = 64;
    if id.is_empty() {
        return None;
    }
    // SAFETY: every pointer outlives its call; the bitmap and the
    // screen's context are given back.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let item: IShellItemImageFactory =
            SHCreateItemFromParsingName(&HSTRING::from(format!("shell:AppsFolder\\{id}")), None).ok()?;
        let bitmap = item.GetImage(SIZE { cx: SIDE, cy: SIDE }, SIIGBF_ICONONLY).ok()?;
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SIDE,
                // Minus: the top line first.
                biHeight: -SIDE,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut dots = vec![0u8; (SIDE * SIDE * 4) as usize];
        let screen = GetDC(None);
        let lines = GetDIBits(screen, bitmap, 0, SIDE as u32, Some(dots.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        ReleaseDC(None, screen);
        let _ = DeleteObject(bitmap.into());
        (lines == SIDE).then(|| Pixels { side: SIDE as u32, rgba: to_rgba(dots) })
    }
}
#[cfg(not(windows))]
fn icon_of(_id: &str) -> Option<Pixels> {
    None
}

/// Windows keeps blue first, and old icons have no see-through part.
fn to_rgba(mut dots: Vec<u8>) -> Vec<u8> {
    let plain = dots.chunks_exact(4).all(|d| d[3] == 0);
    for dot in dots.chunks_exact_mut(4) {
        dot.swap(0, 2);
        if plain {
            dot[3] = 255;
        }
        // More colour than it may have draws wrong dots.
        for c in 0..3 {
            dot[c] = dot[c].min(dot[3]);
        }
    }
    dots
}

// ----- files -----

fn bind_files(app: &AppWindow, state: &Arc<AppState>) {
    let desk = app.global::<Desk>();
    if state.adapter.files().is_none() {
        return;
    }
    let now = chrono::Local::now().timestamp();
    SHELF.with_borrow_mut(|s| {
        s.seen = load_pref("files_seen").and_then(|t| t.parse().ok()).unwrap_or(now);
    });
    let (w, st) = (app.as_weak(), state.clone());
    let wanted = move || {
        if let Some(app) = w.upgrade() {
            show_files(&app, &st);
        }
    };
    wanted();
    desk.on_files_wanted(wanted.clone());
    SHELF.with_borrow(|s| {
        let st = state.clone();
        s.timer.start(slint::TimerMode::Repeated, Duration::from_millis(500), move || {
            if st.adapter.files().is_some_and(|f| f.change() != SHELF.with_borrow(|s| s.change)) {
                wanted();
            }
        });
    });
    let (w, st) = (app.as_weak(), state.clone());
    desk.on_files_pick(move || {
        let (w2, st) = (w.clone(), st.clone());
        let owner = w.upgrade().and_then(|app| owner_of(&app));
        std::thread::spawn(move || send(&w2, &st, pick(owner)));
    });
    let st = state.clone();
    desk.on_files_open_folder(move || {
        if let Some(files) = st.adapter.files() {
            explorer(format!("\"{}\"", files.folder().display()));
        }
    });
    let st = state.clone();
    desk.on_files_forget(move || {
        if let Some(files) = st.adapter.files() {
            files.forget_moved();
        }
    });
    let st = state.clone();
    desk.on_file_cancel(move |id| {
        if let (Some(files), Ok(id)) = (st.adapter.files(), id.parse()) {
            files.cancel(id);
        }
    });
    let (w, st) = (app.as_weak(), state.clone());
    desk.on_file_open(move |id| {
        let Some(path) = place_of(&st, &id) else { return gone(&w) };
        // A program from outside is shown, not started, by one click.
        explorer(if is_program(&path) { format!("/select,\"{}\"", path.display()) } else { format!("\"{}\"", path.display()) });
    });
    let (w, st) = (app.as_weak(), state.clone());
    desk.on_file_show(move |id| {
        let Some(path) = place_of(&st, &id) else { return gone(&w) };
        explorer(format!("/select,\"{}\"", path.display()));
    });
    watch_drops(app, state);
    take_over(&app.as_weak(), state);
}

fn gone(w: &Weak<AppWindow>) {
    notice(w, "The file is no longer there.".into());
}

fn place_of(state: &AppState, id: &str) -> Option<PathBuf> {
    let id: u32 = id.parse().ok()?;
    let path = state.adapter.files()?.moved().into_iter().find(|m| m.id == id)?.path;
    path.is_file().then_some(path)
}

fn is_program(path: &Path) -> bool {
    const RUNS: [&str; 18] = ["exe", "msi", "bat", "cmd", "com", "scr", "ps1", "vbs", "vbe", "js", "jse", "wsf", "hta", "lnk", "reg", "msix", "appx", "jar"];
    path.extension().is_some_and(|e| RUNS.contains(&e.to_string_lossy().to_lowercase().as_str()))
}

/// What the line under a file's name says.
fn facts(one: &Moved) -> String {
    use chrono::TimeZone;
    let size = size_in_words(one.size);
    let when = match chrono::Local.timestamp_opt(one.when, 0).single() {
        Some(t) if t.date_naive() == chrono::Local::now().date_naive() => t.format("%H:%M").to_string(),
        Some(t) => t.format("%d.%m.%Y, %H:%M").to_string(),
        None => String::new(),
    };
    match (one.state, one.to_phone) {
        (MoveState::Done, true) => format!("Sent to your phone. {size}, {when}"),
        (MoveState::Done, false) => format!("From your phone. {size}, {when}"),
        (MoveState::Waiting, _) => format!("Waits for your phone. {size}"),
        (MoveState::Moving, _) => format!("On its way: {} of {size}", size_in_words(one.done)),
        (MoveState::Failed, _) => format!("Did not work. {}", one.why),
    }
}

fn item(one: &Moved) -> FileItem {
    FileItem {
        id: one.id.to_string().into(),
        name: one.name.as_str().into(),
        facts: facts(one).into(),
        to_phone: one.to_phone,
        state: match one.state {
            MoveState::Waiting => "waiting",
            MoveState::Moving => "moving",
            MoveState::Done => "done",
            MoveState::Failed => "failed",
        }.into(),
        part: if one.size == 0 { 0.0 } else { (one.done as f64 / one.size as f64) as f32 },
        here: !one.path.as_os_str().is_empty() && one.path.is_file(),
    }
}

fn show_files(app: &AppWindow, state: &AppState) {
    let Some(files) = state.adapter.files() else { return };
    let desk = app.global::<Desk>();
    SHELF.with_borrow_mut(|s| s.change = files.change());
    let moved = files.moved();
    let kind = desk.get_files_kind();
    let (moving, done): (Vec<&Moved>, Vec<&Moved>) =
        moved.iter().partition(|m| matches!(m.state, MoveState::Waiting | MoveState::Moving));
    if let Some(rows) = fresh(desk.get_files_moving(), moving.into_iter().map(item).collect()) {
        desk.set_files_moving(rows);
    }
    let done = done.into_iter().filter(|m| kind == 0 || m.to_phone == (kind == 2)).map(item).collect();
    if let Some(rows) = fresh(desk.get_files(), done) {
        desk.set_files(rows);
    }
    desk.set_files_folder(files.folder().display().to_string().into());

    // A number on the rail for what came while nobody looked.
    let came = |after: i64| moved.iter().filter(move |m| !m.to_phone && m.state == MoveState::Done && m.when > after);
    let newest = came(0).map(|m| m.when).max().unwrap_or(0);
    let looking = app.window().is_visible() && app.get_page() == FILES_PAGE;
    let new = SHELF.with_borrow_mut(|s| {
        if looking && newest > s.seen {
            s.seen = newest;
            save_pref("files_seen", &newest.to_string());
        }
        came(s.seen).count()
    });
    desk.set_files_new(new as i32);
}

/// Send these, and say how it went.
fn send(w: &Weak<AppWindow>, state: &AppState, paths: Vec<PathBuf>) {
    let all = paths.len();
    let mut last = String::new();
    let mut sent = 0;
    for path in paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        match state.adapter.send_to_phone(&path) {
            Ok(said) => {
                sent += 1;
                last = said;
            }
            Err(why) => notice(w, format!("{name}: {why}")),
        }
    }
    if sent > 1 {
        last = if sent == all { format!("{sent} files go to your phone.") } else { format!("{sent} of {all} files go to your phone.") };
    }
    if sent > 0 {
        notice(w, last);
    }
}

#[cfg(windows)]
fn owner_of(app: &AppWindow) -> Option<isize> {
    notch::handle_of(app.window()).map(|h| h.0 as isize)
}
#[cfg(not(windows))]
fn owner_of(_app: &AppWindow) -> Option<isize> {
    None
}

/// The window of Windows for choosing files.
#[cfg(windows)]
fn pick(owner: Option<isize>) -> Vec<PathBuf> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, SIGDN_FILESYSPATH};
    // SAFETY: a thread of its own; every object dies before COM is let
    // go, and each name Windows made is given back.
    unsafe {
        if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
            return Vec::new();
        }
        let chosen = || -> windows::core::Result<Vec<PathBuf>> {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetOptions(dialog.GetOptions()? | FOS_ALLOWMULTISELECT | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST)?;
            dialog.Show(owner.map(|h| HWND(h as *mut _)))?;
            let results = dialog.GetResults()?;
            let mut paths = Vec::new();
            for i in 0..results.GetCount()? {
                let name = results.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
                paths.extend(name.to_string().ok().map(PathBuf::from));
                CoTaskMemFree(Some(name.0 as *const _));
            }
            Ok(paths)
        };
        let paths = chosen().unwrap_or_default();
        CoUninitialize();
        paths
    }
}
#[cfg(not(windows))]
fn pick(_owner: Option<isize>) -> Vec<PathBuf> {
    Vec::new()
}

/// Start the Explorer with one argument, written as it wants it.
fn explorer(argument: String) -> bool {
    let mut command = providers::quiet_command("explorer.exe");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.raw_arg(argument);
    }
    #[cfg(not(windows))]
    command.arg(argument);
    command.spawn().is_ok()
}

/// Files dropped anywhere on the window go to the phone.
fn watch_drops(app: &AppWindow, state: &Arc<AppState>) {
    use slint::winit_030::{winit::event::WindowEvent, EventResult, WinitWindowAccessor};
    let (w, st) = (app.as_weak(), state.clone());
    // Windows tells of several files one by one.
    let dropped: std::rc::Rc<RefCell<Vec<PathBuf>>> = Default::default();
    app.window().on_winit_window_event(move |_, event| {
        let hover = |on: bool| {
            if let Some(app) = w.upgrade() {
                app.global::<Desk>().set_drop_here(on);
            }
        };
        match event {
            WindowEvent::HoveredFile(_) => hover(true),
            WindowEvent::HoveredFileCancelled => hover(false),
            WindowEvent::DroppedFile(path) => {
                hover(false);
                let first = dropped.borrow().is_empty();
                dropped.borrow_mut().push(path.clone());
                if first {
                    let (w, st, dropped) = (w.clone(), st.clone(), dropped.clone());
                    slint::Timer::single_shot(Duration::from_millis(150), move || {
                        let paths = dropped.take();
                        if let Some(app) = w.upgrade() {
                            app.set_page(FILES_PAGE);
                        }
                        let w = w.clone();
                        std::thread::spawn(move || send(&w, &st, paths));
                    });
                }
            }
            _ => {}
        }
        EventResult::Propagate
    });
}

// ----- "Send to" in the Explorer -----

fn basket() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("SayDesk").join("to-phone")
}

/// Leave these for the running app.
pub fn hand_over(paths: &[String]) {
    lay_down(&basket(), paths);
}

fn lay_down(basket: &Path, paths: &[String]) {
    let whole: Vec<PathBuf> = paths.iter().filter_map(|p| std::path::absolute(p).ok()).collect();
    let Ok(text) = serde_json::to_string(&whole) else { return };
    let _ = std::fs::create_dir_all(basket);
    let stamp = chrono::Local::now().timestamp_micros();
    let _ = std::fs::write(basket.join(format!("{stamp}-{}.json", std::process::id())), text);
}

/// What lies there, and take it away.
fn pick_up(basket: &Path) -> Vec<PathBuf> {
    let Ok(folder) = std::fs::read_dir(basket) else { return Vec::new() };
    let mut lists: Vec<PathBuf> = folder.flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
    lists.sort();
    let mut paths = Vec::new();
    for list in lists {
        let text = std::fs::read_to_string(&list).unwrap_or_default();
        let _ = std::fs::remove_file(&list);
        paths.extend(serde_json::from_str::<Vec<PathBuf>>(&text).unwrap_or_default());
    }
    paths
}

/// Send what the Explorer left. True when there was something.
pub fn take_over(w: &Weak<AppWindow>, state: &Arc<AppState>) -> bool {
    let paths = pick_up(&basket());
    if paths.is_empty() {
        return false;
    }
    let (w, state) = (w.clone(), state.clone());
    std::thread::spawn(move || {
        ui(&w, |app| app.set_page(FILES_PAGE));
        send(&w, &state, paths);
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(state: MoveState, to_phone: bool) -> Moved {
        Moved {
            id: 7, name: "holiday.jpg".into(), path: PathBuf::new(), size: 2_000_000, done: 500_000, to_phone, state,
            when: chrono::Local::now().timestamp(), why: "Cancelled.".into(),
        }
    }

    #[test]
    fn a_file_says_where_it_is() {
        let line = |state, to_phone| facts(&moved(state, to_phone));
        assert!(line(MoveState::Done, false).starts_with("From your phone. "));
        assert!(line(MoveState::Done, true).starts_with("Sent to your phone. "));
        assert!(line(MoveState::Moving, true).contains(" of "));
        assert_eq!(line(MoveState::Failed, true), "Did not work. Cancelled.");
        assert_eq!(item(&moved(MoveState::Moving, true)).part, 0.25);
        assert!(!item(&moved(MoveState::Done, false)).here);
    }

    #[test]
    fn a_program_from_the_phone_is_not_started() {
        assert!(is_program(Path::new("C:/a/Setup.EXE")) && is_program(Path::new("x.ps1")));
        assert!(!is_program(Path::new("a.exe.jpg")) && !is_program(Path::new("notes")));
    }

    #[test]
    fn what_the_explorer_leaves_is_taken_once_and_in_order() {
        let folder = std::env::temp_dir().join(format!("saydesk-basket-{}", std::process::id()));
        lay_down(&folder, &["C:/Users/a b/\u{9ab}\u{9be}\u{987}\u{9b2}.pdf".into(), "C:/two.txt".into()]);
        std::thread::sleep(Duration::from_millis(5));
        lay_down(&folder, &["C:/three.txt".into()]);
        std::fs::write(folder.join("notes.txt"), "not mine").unwrap();
        let names: Vec<String> = pick_up(&folder).iter().map(|p| p.file_name().unwrap().to_string_lossy().to_string()).collect();
        assert_eq!(names, ["\u{9ab}\u{9be}\u{987}\u{9b2}.pdf", "two.txt", "three.txt"]);
        assert!(pick_up(&folder).is_empty());
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn colours_of_an_icon_come_right() {
        // Blue first, half see-through; and one that has too much colour.
        assert_eq!(to_rgba(vec![10, 20, 30, 128, 200, 0, 0, 100]), [30, 20, 10, 128, 0, 0, 100, 100]);
        // An old icon without a see-through part is not invisible.
        assert_eq!(to_rgba(vec![1, 2, 3, 0]), [3, 2, 1, 255]);
    }

    #[cfg(windows)]
    #[test]
    fn the_start_menu_has_apps_with_icons() {
        let apps = my_apps::installed();
        let with = apps.iter().take(30).filter(|a| icon_of(&a.id).is_some()).count();
        println!("{} apps, {with} icons among the first 30", apps.len());
        assert!(apps.is_empty() || with * 10 >= apps.len().min(30) * 8);
    }
}
